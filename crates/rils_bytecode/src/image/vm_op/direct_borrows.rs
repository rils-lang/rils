//! Link-time peephole pass fusing ephemeral [`VmOp::BorrowLocalFast`] into leaf
//! [`VmOp::CallNativeRaw`] receiver/key arguments (`direct_arg0` / `direct_arg1`).
//!
//! For non-reentrant leaf collection/map operations (`Vec::push`, `HashMap::get_cloned`,
//! `HashMap::insert`, `BTreeMap::*`, `VecDeque::*`, `BinaryHeap::*`, etc.), an immediately
//! consumed `BorrowLocalFast` that is never read anywhere else performs a net-zero
//! `BorrowHeader::inc_borrow` + `dec_borrow` pair. Fusing it eliminates the 16-byte `VmRef`
//! write, drop-bit toggle, `BorrowHeader` updates, and post-call `drop_ref`.

use crate::image::{FramePlan, LayoutTable, raw_native::RawNativePlan};

use super::{
    CallDirectData, CallDirectFastData, CallNativeRawData, CallValueData, ColdOp, CompiledPlace,
    DirectLocalBorrow, FastParamCopy, IterNextData, SlotRef, VmOp,
    finalize::{count_reads, written_range},
    optimize::{ranges_overlap, read_count},
};

#[derive(Clone, Copy)]
struct PendingBorrow {
    borrow_pc: usize,
    dst_off: u16,
    src_off: u16,
    src_size: u32,
    hdr_idx: u16,
    local_bit: u16,
    mutable: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn pass_fuse_direct_native_borrows(
    ops: &mut [VmOp],
    is_leader: &[bool],
    plan: &FramePlan,
    layouts: &LayoutTable,
    cold_ops: &[ColdOp],
    call_directs: &[CallDirectData],
    call_values: &[CallValueData],
    fast_calls: &[CallDirectFastData],
    fast_param_copies: &[FastParamCopy],
    raw_native_calls: &mut [CallNativeRawData],
    raw_natives: &[RawNativePlan],
    iter_nexts: &[IterNextData],
    return_slots: &[SlotRef],
    arg_lists: &[Box<[SlotRef]>],
    places: &[CompiledPlace],
) {
    if raw_native_calls.is_empty() {
        return;
    }

    let mut read_counts = vec![0u32; plan.total_bytes as usize];
    count_reads(
        ops,
        plan,
        cold_ops,
        call_directs,
        call_values,
        fast_calls,
        fast_param_copies,
        raw_native_calls,
        iter_nexts,
        return_slots,
        arg_lists,
        places,
        &mut read_counts,
    );

    let local_size_at = |src_off: u16| -> u32 {
        let off = u32::from(src_off);
        plan.local_slots
            .iter()
            .find(|s| s.byte_offset == off)
            .map_or(16, |s| layouts.get(s.layout_id).size.max(1))
    };

    let mut pending: Vec<PendingBorrow> = Vec::new();
    for pc in 0..ops.len() {
        if is_leader[pc] {
            pending.clear();
        }
        match ops[pc] {
            VmOp::Nop => {}
            VmOp::BorrowLocalFast {
                dst_off,
                src_off,
                hdr_idx,
                dst_bit_mut,
                local_bit,
            } => {
                // Writing `dst_off` (16B VmRef) invalidates any pending borrow overlapping it.
                pending.retain(|p| {
                    !ranges_overlap(u32::from(p.dst_off), 16, u32::from(dst_off), 16)
                        && !ranges_overlap(u32::from(p.src_off), p.src_size, u32::from(dst_off), 16)
                });
                if read_count(&read_counts, u32::from(dst_off)) == 1 {
                    pending.push(PendingBorrow {
                        borrow_pc: pc,
                        dst_off,
                        src_off,
                        src_size: local_size_at(src_off),
                        hdr_idx,
                        local_bit,
                        mutable: (dst_bit_mut & 0x8000) != 0,
                    });
                }
            }
            VmOp::CallNativeRaw { call_idx } => {
                let call = &mut raw_native_calls[call_idx as usize];
                let raw_plan = &raw_natives[call.plan_idx as usize];
                let args = &arg_lists[call.args_idx as usize];
                if raw_plan.supports_direct_arg0()
                    && !args.is_empty()
                    && call.direct_arg0.is_none()
                    && let Some(pos) = pending
                        .iter()
                        .position(|p| u32::from(p.dst_off) == args[0].byte_offset)
                {
                    let p = pending.remove(pos);
                    call.direct_arg0 = Some(DirectLocalBorrow {
                        src_off: p.src_off,
                        hdr_idx: p.hdr_idx,
                        local_bit: p.local_bit,
                        mutable: p.mutable,
                    });
                    ops[p.borrow_pc] = VmOp::Nop;
                }
                if call.is_leaf {
                    if raw_plan.supports_direct_arg1()
                        && args.len() >= 2
                        && call.direct_arg1.is_none()
                        && let Some(pos) = pending.iter().position(|p| {
                            u32::from(p.dst_off) == args[1].byte_offset
                                && call.direct_arg0.is_none_or(|d0| {
                                    d0.hdr_idx != p.hdr_idx || (!d0.mutable && !p.mutable)
                                })
                        })
                    {
                        let p = pending.remove(pos);
                        call.direct_arg1 = Some(DirectLocalBorrow {
                            src_off: p.src_off,
                            hdr_idx: p.hdr_idx,
                            local_bit: p.local_bit,
                            mutable: p.mutable,
                        });
                        ops[p.borrow_pc] = VmOp::Nop;
                    }
                    // Retain surviving pending borrows (e.g. outer `&mut counts` across
                    // `key.to_string()` inside `counts.insert(key.to_string(), prev + 1)`),
                    // dropping any whose local or ref slot is touched by this leaf call.
                    let dst_off = call.dst.byte_offset;
                    let dst_size = layouts.get(call.dst.layout_id).size.max(1);
                    pending.retain(|p| {
                        if ranges_overlap(u32::from(p.dst_off), 16, dst_off, dst_size)
                            || ranges_overlap(u32::from(p.src_off), p.src_size, dst_off, dst_size)
                        {
                            return false;
                        }
                        for (i, arg) in args.iter().enumerate() {
                            if (i == 0 && call.direct_arg0.is_some())
                                || (i == 1 && call.direct_arg1.is_some())
                            {
                                continue;
                            }
                            let arg_sz = layouts.get(arg.layout_id).size.max(1);
                            if ranges_overlap(u32::from(p.dst_off), 16, arg.byte_offset, arg_sz)
                                || ranges_overlap(
                                    u32::from(p.src_off),
                                    p.src_size,
                                    arg.byte_offset,
                                    arg_sz,
                                )
                            {
                                return false;
                            }
                        }
                        if let Some(d0) = call.direct_arg0
                            && d0.hdr_idx == p.hdr_idx
                        {
                            return false;
                        }
                        if let Some(d1) = call.direct_arg1
                            && d1.hdr_idx == p.hdr_idx
                        {
                            return false;
                        }
                        true
                    });
                } else {
                    pending.clear();
                }
            }
            VmOp::Cold { idx } => match cold_ops[idx as usize] {
                ColdOp::LoadStrLit { dst, .. }
                | ColdOp::LoadString { dst, .. }
                | ColdOp::BuildOptionNone { dst }
                | ColdOp::BuildOptionSome { dst, .. }
                | ColdOp::BuildResultOk { dst, .. }
                | ColdOp::BuildResultErr { dst, .. }
                | ColdOp::ConstructStruct { dst, .. }
                | ColdOp::ConstructEnum { dst, .. }
                | ColdOp::BuildTuple { dst, .. }
                | ColdOp::BuildArray { dst, .. }
                | ColdOp::BuildRepeatArray { dst, .. }
                | ColdOp::BuildRange { dst, .. } => {
                    let dst_sz = layouts.get(dst.layout_id).size.max(1);
                    let src_clobbered = |p: &PendingBorrow| -> bool {
                        match cold_ops[idx as usize] {
                            ColdOp::BuildOptionSome { src, .. }
                            | ColdOp::BuildResultOk { src, .. }
                            | ColdOp::BuildResultErr { src, .. } => {
                                let sz = layouts.get(src.layout_id).size.max(1);
                                ranges_overlap(
                                    u32::from(p.src_off),
                                    p.src_size,
                                    src.byte_offset,
                                    sz,
                                ) || ranges_overlap(u32::from(p.dst_off), 16, src.byte_offset, sz)
                            }
                            ColdOp::ConstructStruct { args_idx, .. }
                            | ColdOp::ConstructEnum { args_idx, .. }
                            | ColdOp::BuildTuple { args_idx, .. }
                            | ColdOp::BuildArray { args_idx, .. } => {
                                arg_lists[args_idx as usize].iter().any(|a| {
                                    let sz = layouts.get(a.layout_id).size.max(1);
                                    ranges_overlap(
                                        u32::from(p.src_off),
                                        p.src_size,
                                        a.byte_offset,
                                        sz,
                                    ) || ranges_overlap(u32::from(p.dst_off), 16, a.byte_offset, sz)
                                })
                            }
                            _ => false,
                        }
                    };
                    pending.retain(|p| {
                        !ranges_overlap(u32::from(p.dst_off), 16, dst.byte_offset, dst_sz)
                            && !ranges_overlap(
                                u32::from(p.src_off),
                                p.src_size,
                                dst.byte_offset,
                                dst_sz,
                            )
                            && !src_clobbered(p)
                    });
                }
                ColdOp::TakeLocal { dst, local } => {
                    let local_slot = plan.local_slots[local as usize];
                    let local_sz = layouts.get(local_slot.layout_id).size.max(1);
                    let dst_sz = layouts.get(dst.layout_id).size.max(1);
                    pending.retain(|p| {
                        !ranges_overlap(u32::from(p.dst_off), 16, dst.byte_offset, dst_sz)
                            && !ranges_overlap(
                                u32::from(p.src_off),
                                p.src_size,
                                dst.byte_offset,
                                dst_sz,
                            )
                            && !ranges_overlap(
                                u32::from(p.src_off),
                                p.src_size,
                                local_slot.byte_offset,
                                local_sz,
                            )
                    });
                }
                ColdOp::TakePlace { dst, place_idx } => {
                    let place = &places[place_idx as usize];
                    if place
                        .steps
                        .iter()
                        .any(|s| matches!(s, super::CompiledPlaceStep::MapIndex { .. }))
                    {
                        pending.clear();
                    } else {
                        let local_slot = plan.local_slots[place.local as usize];
                        let local_sz = layouts.get(local_slot.layout_id).size.max(1);
                        let dst_sz = layouts.get(dst.layout_id).size.max(1);
                        pending.retain(|p| {
                            !ranges_overlap(u32::from(p.dst_off), 16, dst.byte_offset, dst_sz)
                                && !ranges_overlap(
                                    u32::from(p.src_off),
                                    p.src_size,
                                    dst.byte_offset,
                                    dst_sz,
                                )
                                && !ranges_overlap(
                                    u32::from(p.src_off),
                                    p.src_size,
                                    local_slot.byte_offset,
                                    local_sz,
                                )
                        });
                    }
                }
                _ => pending.clear(),
            },
            op => {
                if is_safe_intervening_op(op)
                    && let Some((w_off, w_size)) = written_range(op)
                {
                    pending.retain(|p| {
                        !ranges_overlap(u32::from(p.dst_off), 16, w_off, w_size)
                            && !ranges_overlap(u32::from(p.src_off), p.src_size, w_off, w_size)
                    });
                } else {
                    pending.clear();
                }
            }
        }
    }
}

/// Pure intra-block ops that never mutate external locals, borrow headers, or call into Rils.
fn is_safe_intervening_op(op: VmOp) -> bool {
    matches!(
        op,
        VmOp::LoadImm8 { .. }
            | VmOp::LoadImm16 { .. }
            | VmOp::LoadImm32 { .. }
            | VmOp::LoadImm64 { .. }
            | VmOp::LoadImm128 { .. }
            | VmOp::Copy4 { .. }
            | VmOp::Copy8 { .. }
            | VmOp::CopyBitwise { .. }
            | VmOp::LoadFieldChecked4 { .. }
            | VmOp::LoadFieldChecked8 { .. }
            | VmOp::LoadCapture4 { .. }
            | VmOp::LoadCapture8 { .. }
            | VmOp::DerefFieldCopy4 { .. }
            | VmOp::DerefFieldCopy8 { .. }
            | VmOp::ReadTagSum { .. }
            | VmOp::ReadTagRefSum { .. }
            | VmOp::ReadTagRefU32 { .. }
            | VmOp::ReadRefField4 { .. }
            | VmOp::ReadRefField8 { .. }
            | VmOp::CopyStrRef { .. }
            | VmOp::StrSliceLen { .. }
            | VmOp::OptionUnwrapOr4 { .. }
            | VmOp::OptionUnwrapOr8 { .. }
            | VmOp::VecGet4 { .. }
            | VmOp::VecGet8 { .. }
            | VmOp::AddI32 { .. }
            | VmOp::SubI32 { .. }
            | VmOp::MulI32 { .. }
            | VmOp::RemI32 { .. }
            | VmOp::LtI32 { .. }
            | VmOp::LeI32 { .. }
            | VmOp::EqI32 { .. }
            | VmOp::AddI32Imm { .. }
            | VmOp::SubI32Imm { .. }
            | VmOp::MulI32Imm { .. }
            | VmOp::RemI32Imm { .. }
            | VmOp::AddUsize { .. }
            | VmOp::AddUsizeImm { .. }
            | VmOp::RemUsizeImm { .. }
            | VmOp::LtUsize { .. }
            | VmOp::AddF64 { .. }
            | VmOp::SubF64 { .. }
            | VmOp::MulF64 { .. }
            | VmOp::DivF64 { .. }
            | VmOp::LtF64 { .. }
            | VmOp::LeF64 { .. }
            | VmOp::AddF32 { .. }
            | VmOp::SubF32 { .. }
            | VmOp::MulF32 { .. }
            | VmOp::DivF32 { .. }
            | VmOp::LtF32 { .. }
            | VmOp::LeF32 { .. }
            | VmOp::IntBin { .. }
            | VmOp::FloatBin { .. }
            | VmOp::NumUnary { .. }
            | VmOp::IntCast { .. }
    )
}
