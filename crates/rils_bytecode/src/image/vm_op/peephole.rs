//! Intra-block peephole fusions for `VmRef` dereferences, match projections,
//! scrutinee elision, and direct-local `CallValue` dispatch.

use super::{
    CallDirectData, CallDirectFastData, CallNativeRawData, CallValueData, ColdOp, CompiledPlace,
    CompiledPlaceStep, FastParamCopy, IterNextData, SlotRef, VmOp,
    optimize::{USIZE_BYTES, ranges_overlap},
};
use crate::image::{FramePlan, LayoutTable, LocalStorageKind, VmLayoutKind};

/// Fuses intra-block `TakeLocal/CloneVmRef(&Copy) + Deref` into `DerefFieldCopy4/8`
/// and `TakeLocal(Callable) + pure scalar ops + CallValue` into direct-local `CallValue`.
pub(super) fn pass_fuse_local_deref_and_call_value(
    ops: &mut [VmOp],
    is_leader: &[bool],
    plan: &FramePlan,
    layouts: &LayoutTable,
    cold_ops: &[ColdOp],
    call_values: &mut [CallValueData],
) {
    let len = ops.len();
    let mut i = 0;
    while i < len {
        // Case 1: `CloneVmRef` (from shared `&T` local) immediately followed by `Cold(Deref)`.
        if let VmOp::CloneVmRef {
            dst_off: r_ref,
            src_off: local_off,
            src_bit: alive_bit,
            ..
        } = ops[i]
            && i + 1 < len
            && !is_leader[i + 1]
            && let VmOp::Cold { idx: next_idx } = ops[i + 1]
            && let ColdOp::Deref {
                dst: deref_dst,
                src: deref_src,
            } = cold_ops[next_idx as usize]
            && deref_src.byte_offset == u32::from(r_ref)
            && deref_dst.drop_bit_len == 0
        {
            let dst_layout = layouts.get(deref_dst.layout_id);
            if dst_layout.is_bitwise_copy()
                && !dst_layout.contains_refs()
                && let Ok(dst_off) = u16::try_from(deref_dst.byte_offset)
            {
                let fused = match dst_layout.size {
                    4 => Some(VmOp::DerefFieldCopy4 {
                        dst_off,
                        ref_off: local_off,
                        field_off: 0,
                        alive_bit,
                        place_idx: u16::MAX,
                    }),
                    8 => Some(VmOp::DerefFieldCopy8 {
                        dst_off,
                        ref_off: local_off,
                        field_off: 0,
                        alive_bit,
                        place_idx: u16::MAX,
                    }),
                    _ => None,
                };
                if let Some(op) = fused {
                    ops[i] = op;
                    ops[i + 1] = VmOp::Nop;
                    i += 2;
                    continue;
                }
            }
        }

        // Case 2: `Cold(TakeLocal)` on an inline `VmRef` or `Callable` local.
        let VmOp::Cold { idx } = ops[i] else {
            i += 1;
            continue;
        };
        let ColdOp::TakeLocal { dst, local } = cold_ops[idx as usize] else {
            i += 1;
            continue;
        };
        let slot = plan.local_slots[local as usize];
        if slot.storage_kind != LocalStorageKind::Inline
            || slot.borrow_header_index != u16::MAX
            || slot.drop_bit_len != 1
        {
            i += 1;
            continue;
        }
        match layouts.get(slot.layout_id).kind {
            VmLayoutKind::VmRef { inner, .. } => {
                if i + 1 < len
                    && !is_leader[i + 1]
                    && let VmOp::Cold { idx: next_idx } = ops[i + 1]
                    && let ColdOp::Deref {
                        dst: deref_dst,
                        src: deref_src,
                    } = cold_ops[next_idx as usize]
                    && deref_src.byte_offset == dst.byte_offset
                    && deref_dst.drop_bit_len == 0
                    && deref_dst.layout_id == inner
                {
                    let inner_layout = layouts.get(inner);
                    if inner_layout.is_bitwise_copy()
                        && !inner_layout.contains_refs()
                        && let (Ok(dst_off), Ok(ref_off)) = (
                            u16::try_from(deref_dst.byte_offset),
                            u16::try_from(slot.byte_offset),
                        )
                    {
                        let fused = match inner_layout.size {
                            4 => Some(VmOp::DerefFieldCopy4 {
                                dst_off,
                                ref_off,
                                field_off: 0,
                                alive_bit: slot.drop_bit_start,
                                place_idx: u16::MAX,
                            }),
                            8 => Some(VmOp::DerefFieldCopy8 {
                                dst_off,
                                ref_off,
                                field_off: 0,
                                alive_bit: slot.drop_bit_start,
                                place_idx: u16::MAX,
                            }),
                            _ => None,
                        };
                        if let Some(op) = fused {
                            ops[i] = op;
                            ops[i + 1] = VmOp::Nop;
                            i += 2;
                            continue;
                        }
                    }
                }
            }
            VmLayoutKind::Callable => {
                let mut j = i + 1;
                while j < len && !is_leader[j] {
                    match ops[j] {
                        VmOp::CallValue { call_idx } => {
                            let call = &mut call_values[call_idx as usize];
                            if call.callee.byte_offset == dst.byte_offset
                                && call.callee_local == u32::MAX
                            {
                                call.callee_local = local;
                                ops[i] = VmOp::Nop;
                            }
                            break;
                        }
                        op if is_pure_register_op_not_touching(op, dst.byte_offset, 8) => {
                            j += 1;
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Fuses zero-borrow match field reads (`ReadRefField4`/`8`) and eliminates redundant
/// synthetic match scrutinee `VmRef` copies when safe.
#[allow(clippy::too_many_arguments)]
pub(super) fn pass_fuse_ref_projections_and_scrutinee(
    ops: &mut [VmOp],
    is_leader: &[bool],
    plan: &FramePlan,
    layouts: &LayoutTable,
    cold_ops: &[ColdOp],
    call_directs: &[CallDirectData],
    call_values: &[CallValueData],
    fast_calls: &[CallDirectFastData],
    fast_param_copies: &[FastParamCopy],
    raw_native_calls: &[CallNativeRawData],
    iter_nexts: &[IterNextData],
    return_slots: &[SlotRef],
    arg_lists: &[Box<[SlotRef]>],
    places: &[CompiledPlace],
) {
    let frame_len = plan.total_bytes as usize;
    let mut mentions = vec![0u32; frame_len];
    count_slot_mentions(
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
        &mut mentions,
    );

    let len = ops.len();

    // Pattern A & B: fuse `ProjectRefField` + immediate scalar `Deref` (literal probe or
    // single-use Copy binding `*amount` / `*value`) into zero-borrow `ReadRefField4`/`8`.
    let mut i = 0;
    while i < len {
        let VmOp::ProjectRefField {
            dst_off: r_ref,
            src_off: parent_off,
            byte_off,
            cold_idx,
            ..
        } = ops[i]
        else {
            i += 1;
            continue;
        };

        // Pattern A: `ProjectRefField(r_ref)` + `[LoadImm*]` + `Cold(Deref(r_val <- r_ref))`
        // + optional dead `DropVmRef(r_ref)`.
        let mut j = i + 1;
        while j < len && !is_leader[j] {
            match ops[j] {
                VmOp::Nop => j += 1,
                VmOp::LoadImm8 { dst_off, .. }
                | VmOp::LoadImm16 { dst_off, .. }
                | VmOp::LoadImm32 { dst_off, .. }
                | VmOp::LoadImm64 { dst_off, .. }
                    if !ranges_overlap(dst_off, 8, u32::from(r_ref), 16)
                        && !ranges_overlap(dst_off, 8, u32::from(parent_off), 16) =>
                {
                    j += 1;
                }
                _ => break,
            }
        }
        if j < len
            && !is_leader[j]
            && let VmOp::Cold { idx: deref_cidx } = ops[j]
            && let ColdOp::Deref {
                dst: deref_dst,
                src: deref_src,
            } = cold_ops[deref_cidx as usize]
            && deref_src.byte_offset == u32::from(r_ref)
            && deref_dst.drop_bit_len == 0
        {
            let dst_layout = layouts.get(deref_dst.layout_id);
            let mut drop_pcs = Vec::new();
            for (pc, &op) in ops.iter().enumerate() {
                if let VmOp::DropVmRef { ref_off, .. } = op
                    && ref_off == u32::from(r_ref)
                {
                    drop_pcs.push(pc);
                }
            }
            // Expected mentions of `r_ref`: 1 (ProjectRefField) + 1 (Deref) + dead DropVmRefs.
            let expected_mentions = 2 + drop_pcs.len() as u32;
            if dst_layout.is_bitwise_copy()
                && !dst_layout.contains_refs()
                && mentions[usize::from(r_ref)] == expected_mentions
                && let Ok(dst_off) = u16::try_from(deref_dst.byte_offset)
            {
                let fused = match dst_layout.size {
                    4 => Some(VmOp::ReadRefField4 {
                        dst_off,
                        ref_off: parent_off,
                        byte_off,
                        cold_idx,
                    }),
                    8 => Some(VmOp::ReadRefField8 {
                        dst_off,
                        ref_off: parent_off,
                        byte_off,
                        cold_idx,
                    }),
                    _ => None,
                };
                if let Some(read_op) = fused {
                    ops[i] = VmOp::Nop;
                    ops[j] = read_op;
                    for pc in drop_pcs {
                        ops[pc] = VmOp::Nop;
                    }
                    mentions[usize::from(r_ref)] = 0;
                    i = j + 1;
                    continue;
                }
            }
        }

        // Pattern B: `ProjectRefField(r_ref <- parent + byte_off)`
        //          + `MoveVmRef(local <- r_ref)`
        //          + `DerefFieldCopy4/8(val <- local + 0)`
        //          + `DropVmRef(local)` (plus any scope-exit dead `DropVmRef(local)`s)
        if let Some(i1) = next_non_nop_in_block(ops, is_leader, i)
            && let VmOp::MoveVmRef {
                dst_off: local_off,
                src_off: mv_src,
                dst_bit: local_bit,
                ..
            } = ops[i1]
            && mv_src == r_ref
            && mentions[usize::from(r_ref)] == 2
            && let Some(i2) = next_non_nop_in_block(ops, is_leader, i1)
            && let Some(i3) = next_non_nop_in_block(ops, is_leader, i2)
            && matches!(
                ops[i3],
                VmOp::DropVmRef { ref_off, drop_bit }
                    if ref_off == u32::from(local_off) && drop_bit == u32::from(local_bit)
            )
        {
            let mut local_drop_pcs = Vec::new();
            for (pc, &op) in ops.iter().enumerate() {
                if let VmOp::DropVmRef { ref_off, drop_bit } = op
                    && ref_off == u32::from(local_off)
                    && drop_bit == u32::from(local_bit)
                {
                    local_drop_pcs.push(pc);
                }
            }
            if mentions[usize::from(local_off)] == 2 + local_drop_pcs.len() as u32 {
                let fused = match ops[i2] {
                    VmOp::DerefFieldCopy4 {
                        dst_off: val_off,
                        ref_off,
                        field_off: 0,
                        alive_bit,
                        ..
                    } if ref_off == local_off && alive_bit == local_bit => {
                        Some(VmOp::ReadRefField4 {
                            dst_off: val_off,
                            ref_off: parent_off,
                            byte_off,
                            cold_idx,
                        })
                    }
                    VmOp::DerefFieldCopy8 {
                        dst_off: val_off,
                        ref_off,
                        field_off: 0,
                        alive_bit,
                        ..
                    } if ref_off == local_off && alive_bit == local_bit => {
                        Some(VmOp::ReadRefField8 {
                            dst_off: val_off,
                            ref_off: parent_off,
                            byte_off,
                            cold_idx,
                        })
                    }
                    _ => None,
                };
                if let Some(read_op) = fused {
                    ops[i] = VmOp::Nop;
                    ops[i1] = VmOp::Nop;
                    ops[i2] = read_op;
                    for pc in local_drop_pcs {
                        ops[pc] = VmOp::Nop;
                    }
                    mentions[usize::from(r_ref)] = 0;
                    mentions[usize::from(local_off)] = 0;
                    i = i3 + 1;
                    continue;
                }
            }
        }

        i += 1;
    }

    // Pattern C: elide synthetic match scrutinee `MoveVmRef(scrut <- ev) + CloneVmRef(root <- scrut)`
    // whenever every `DropVmRef(scrut)` immediately follows `DropVmRef(root)` in the same block.
    let mut i = 0;
    while i < len {
        let VmOp::MoveVmRef {
            dst_off: scrut_off,
            src_off: ev_off,
            dst_bit: scrut_bit,
            src_bit: ev_bit,
        } = ops[i]
        else {
            i += 1;
            continue;
        };
        let Some(i1) = next_non_nop_in_block(ops, is_leader, i) else {
            i += 1;
            continue;
        };
        let VmOp::CloneVmRef {
            dst_off: root_off,
            src_off: clone_src,
            dst_bit: root_bit,
            src_bit: clone_src_bit,
        } = ops[i1]
        else {
            i += 1;
            continue;
        };
        if clone_src != scrut_off || clone_src_bit != scrut_bit || scrut_off == root_off {
            i += 1;
            continue;
        }
        // Verify all other mentions of `scrut_off` are `DropVmRef(scrut)` immediately after `DropVmRef(root)`.
        let mut drop_pcs = Vec::new();
        let mut all_valid = true;
        for (pc, &op) in ops.iter().enumerate() {
            if pc == i || pc == i1 {
                continue;
            }
            if let VmOp::DropVmRef { ref_off, drop_bit } = op
                && ref_off == u32::from(scrut_off)
            {
                if drop_bit == u32::from(scrut_bit)
                    && let Some(prev) = prev_non_nop_in_block(ops, is_leader, pc)
                    && matches!(
                        ops[prev],
                        VmOp::DropVmRef {
                            ref_off: r_off,
                            drop_bit: r_bit,
                        } if r_off == u32::from(root_off) && r_bit == u32::from(root_bit)
                    )
                {
                    drop_pcs.push(pc);
                } else {
                    all_valid = false;
                    break;
                }
            }
        }
        if all_valid && mentions[usize::from(scrut_off)] == 2 + drop_pcs.len() as u32 {
            ops[i] = VmOp::Nop;
            ops[i1] = VmOp::MoveVmRef {
                dst_off: root_off,
                src_off: ev_off,
                dst_bit: root_bit,
                src_bit: ev_bit,
            };
            for pc in drop_pcs {
                ops[pc] = VmOp::Nop;
            }
            mentions[usize::from(scrut_off)] = 0;
        }
        i += 1;
    }

    // Pattern D: fold `BorrowLocalFast(ev) + MoveVmRef(root <- ev)` and
    // `CloneVmRef(tmp <- local) + MoveVmRef(root <- tmp)` when the intermediate reg is single-use.
    let mut i = 0;
    while i < len {
        let Some(i1) = next_non_nop_in_block(ops, is_leader, i) else {
            i += 1;
            continue;
        };
        let VmOp::MoveVmRef {
            dst_off: root_off,
            src_off: mv_src,
            dst_bit: root_bit,
            src_bit: mv_src_bit,
        } = ops[i1]
        else {
            i += 1;
            continue;
        };
        match ops[i] {
            VmOp::BorrowLocalFast {
                dst_off,
                src_off,
                hdr_idx,
                dst_bit_mut,
                local_bit,
            } if dst_off == mv_src
                && (dst_bit_mut & 0x7FFF) == mv_src_bit
                && root_bit < 0x8000
                && mentions[usize::from(dst_off)] == 2 =>
            {
                ops[i] = VmOp::BorrowLocalFast {
                    dst_off: root_off,
                    src_off,
                    hdr_idx,
                    dst_bit_mut: root_bit | (dst_bit_mut & 0x8000),
                    local_bit,
                };
                ops[i1] = VmOp::Nop;
                mentions[usize::from(dst_off)] = 0;
            }
            VmOp::CloneVmRef {
                dst_off,
                src_off,
                dst_bit,
                src_bit,
            } if dst_off == mv_src
                && dst_bit == mv_src_bit
                && mentions[usize::from(dst_off)] == 2 =>
            {
                ops[i] = VmOp::CloneVmRef {
                    dst_off: root_off,
                    src_off,
                    dst_bit: root_bit,
                    src_bit,
                };
                ops[i1] = VmOp::Nop;
                mentions[usize::from(dst_off)] = 0;
            }
            _ => {}
        }
        i += 1;
    }
}

fn next_non_nop_in_block(ops: &[VmOp], is_leader: &[bool], pc: usize) -> Option<usize> {
    let mut cur = pc + 1;
    while cur < ops.len() && !is_leader[cur] {
        if !matches!(ops[cur], VmOp::Nop) {
            return Some(cur);
        }
        cur += 1;
    }
    None
}

fn prev_non_nop_in_block(ops: &[VmOp], is_leader: &[bool], pc: usize) -> Option<usize> {
    let mut cur = pc;
    while cur > 0 && !is_leader[cur] {
        cur -= 1;
        if !matches!(ops[cur], VmOp::Nop) {
            return Some(cur);
        }
    }
    None
}

/// Counts every read, write, or drop mention of each frame byte offset across all ops.
#[allow(clippy::too_many_arguments)]
fn count_slot_mentions(
    ops: &[VmOp],
    plan: &FramePlan,
    cold_ops: &[ColdOp],
    call_directs: &[CallDirectData],
    call_values: &[CallValueData],
    fast_calls: &[CallDirectFastData],
    fast_param_copies: &[FastParamCopy],
    raw_native_calls: &[CallNativeRawData],
    iter_nexts: &[IterNextData],
    return_slots: &[SlotRef],
    arg_lists: &[Box<[SlotRef]>],
    places: &[CompiledPlace],
    mentions: &mut [u32],
) {
    let mut bump = |off: u32| {
        if let Some(m) = mentions.get_mut(off as usize) {
            *m = m.saturating_add(1);
        }
    };
    let bump_place = |place: &CompiledPlace, bump: &mut dyn FnMut(u32)| {
        bump(plan.local_slots[place.local as usize].byte_offset);
        for step in &place.steps {
            match step {
                CompiledPlaceStep::ArrayIndex { index_off, .. }
                | CompiledPlaceStep::SliceIndex { index_off, .. }
                | CompiledPlaceStep::MapIndex { index_off, .. }
                | CompiledPlaceStep::DynamicIndex { index_off } => bump(*index_off),
                _ => {}
            }
        }
    };

    for &op in ops {
        match op {
            VmOp::Nop
            | VmOp::Jump { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnFastDropUnit
            | VmOp::MatchFail => {}
            VmOp::LoadImm8 { dst_off, .. }
            | VmOp::LoadImm16 { dst_off, .. }
            | VmOp::LoadImm32 { dst_off, .. }
            | VmOp::LoadImm64 { dst_off, .. }
            | VmOp::LoadImm128 { dst_off, .. } => bump(dst_off),
            VmOp::Copy4 { dst_off, src_off }
            | VmOp::Copy8 { dst_off, src_off }
            | VmOp::CopyBitwise {
                dst_off, src_off, ..
            }
            | VmOp::LoadFieldChecked4 {
                dst_off, src_off, ..
            }
            | VmOp::LoadFieldChecked8 {
                dst_off, src_off, ..
            }
            | VmOp::NumUnary {
                dst_off, src_off, ..
            }
            | VmOp::IntCast {
                dst_off, src_off, ..
            }
            | VmOp::ReadTagSum {
                dst_off, src_off, ..
            }
            | VmOp::StrSliceLen {
                dst_off, src_off, ..
            } => {
                bump(dst_off);
                bump(src_off);
            }
            VmOp::OptionUnwrapOr4 {
                dst_off,
                opt_off,
                def_off,
                ..
            }
            | VmOp::OptionUnwrapOr8 {
                dst_off,
                opt_off,
                def_off,
                ..
            } => {
                bump(u32::from(dst_off));
                bump(u32::from(opt_off));
                bump(u32::from(def_off));
            }
            VmOp::VecGet4 {
                dst_off,
                vec_off,
                idx_off,
                ..
            }
            | VmOp::VecGet8 {
                dst_off,
                vec_off,
                idx_off,
                ..
            } => {
                bump(u32::from(dst_off));
                bump(u32::from(vec_off));
                bump(u32::from(idx_off));
            }
            VmOp::LoadCapture4 {
                dst_off, cap_off, ..
            }
            | VmOp::LoadCapture8 {
                dst_off, cap_off, ..
            } => {
                bump(dst_off);
                bump(cap_off);
            }
            VmOp::StoreCapture4 {
                cap_off, src_off, ..
            }
            | VmOp::StoreCapture8 {
                cap_off, src_off, ..
            } => {
                bump(cap_off);
                bump(src_off);
            }
            VmOp::BorrowLocalFast {
                dst_off, src_off, ..
            }
            | VmOp::MoveVmRef {
                dst_off, src_off, ..
            }
            | VmOp::CloneVmRef {
                dst_off, src_off, ..
            }
            | VmOp::CopyStrRef {
                dst_off, src_off, ..
            }
            | VmOp::ProjectRefField {
                dst_off, src_off, ..
            } => {
                bump(u32::from(dst_off));
                bump(u32::from(src_off));
            }
            VmOp::DerefFieldCopy4 {
                dst_off, ref_off, ..
            }
            | VmOp::DerefFieldCopy8 {
                dst_off, ref_off, ..
            }
            | VmOp::ReadTagRefSum {
                dst_off, ref_off, ..
            }
            | VmOp::ReadTagRefU32 {
                dst_off, ref_off, ..
            }
            | VmOp::ReadRefField4 {
                dst_off, ref_off, ..
            }
            | VmOp::ReadRefField8 {
                dst_off, ref_off, ..
            } => {
                bump(u32::from(dst_off));
                bump(u32::from(ref_off));
            }
            VmOp::StoreDerefFieldCopy4 {
                ref_off, src_off, ..
            }
            | VmOp::StoreDerefFieldCopy8 {
                ref_off, src_off, ..
            } => {
                bump(u32::from(ref_off));
                bump(u32::from(src_off));
            }
            VmOp::ConstructEnum1 {
                dst_off,
                src_off,
                src_bit_and_size,
                ..
            } => {
                bump(u32::from(dst_off));
                if (src_bit_and_size >> 12) != 0 {
                    bump(u32::from(src_off));
                }
            }
            VmOp::DropVmRef { ref_off, .. } | VmOp::DropStrRef { ref_off, .. } => bump(ref_off),
            VmOp::DropLocal { local } => bump(plan.local_slots[local as usize].byte_offset),
            VmOp::AddI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::SubI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::MulI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::RemI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LtI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LeI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::EqI32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::AddUsize {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LtUsize {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::AddF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::SubF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::MulF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::DivF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LtF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LeF64 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::AddF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::SubF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::MulF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::DivF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LtF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::LeF32 {
                dst_off,
                left_off,
                right_off,
            }
            | VmOp::IntBin {
                dst_off,
                left_off,
                right_off,
                ..
            }
            | VmOp::FloatBin {
                dst_off,
                left_off,
                right_off,
                ..
            } => {
                bump(dst_off);
                bump(left_off);
                bump(right_off);
            }
            VmOp::AddI32Imm {
                dst_off, left_off, ..
            }
            | VmOp::SubI32Imm {
                dst_off, left_off, ..
            }
            | VmOp::MulI32Imm {
                dst_off, left_off, ..
            }
            | VmOp::RemI32Imm {
                dst_off, left_off, ..
            }
            | VmOp::AddUsizeImm {
                dst_off, left_off, ..
            }
            | VmOp::RemUsizeImm {
                dst_off, left_off, ..
            } => {
                bump(dst_off);
                bump(left_off);
            }
            VmOp::Branch { cond_off, .. } | VmOp::BranchIfFalse { cond_off, .. } => bump(cond_off),
            VmOp::BranchLtI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchLeI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchEqI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchNeI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchLtUsize {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchLtF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchLtF32 {
                left_off,
                right_off,
                ..
            } => {
                bump(left_off);
                bump(right_off);
            }
            VmOp::BranchLtI32Imm { left_off, .. }
            | VmOp::BranchLeI32Imm { left_off, .. }
            | VmOp::BranchEqI32Imm { left_off, .. }
            | VmOp::BranchNeI32Imm { left_off, .. } => bump(left_off),
            VmOp::SwitchTag { tag_off, .. } => bump(tag_off),
            VmOp::IteratorNext { data_idx, .. } => {
                let d = iter_nexts[data_idx as usize];
                bump(d.iter.byte_offset);
                bump(d.dst.byte_offset);
            }
            VmOp::CallDirect { call_idx } => {
                let d = call_directs[call_idx as usize];
                bump(d.dst.byte_offset);
                for arg in &arg_lists[d.args_idx as usize] {
                    bump(arg.byte_offset);
                }
            }
            VmOp::CallDirectFast { call_idx } => {
                let d = fast_calls[call_idx as usize];
                bump(d.dst_off);
                let s = d.params_start as usize;
                for p in &fast_param_copies[s..s + d.param_count as usize] {
                    bump(p.src_off);
                }
            }
            VmOp::CallValue { call_idx } => {
                let d = call_values[call_idx as usize];
                bump(d.dst.byte_offset);
                if d.callee_local == u32::MAX {
                    bump(d.callee.byte_offset);
                } else {
                    bump(plan.local_slots[d.callee_local as usize].byte_offset);
                }
                for arg in &arg_lists[d.args_idx as usize] {
                    bump(arg.byte_offset);
                }
            }
            VmOp::CallNativeRaw { call_idx } => {
                let d = raw_native_calls[call_idx as usize];
                bump(d.dst.byte_offset);
                for arg in &arg_lists[d.args_idx as usize] {
                    bump(arg.byte_offset);
                }
            }
            VmOp::Return { slot_idx } => bump(return_slots[slot_idx as usize].byte_offset),
            VmOp::ReturnCopy4 { src_off }
            | VmOp::ReturnCopy8 { src_off }
            | VmOp::ReturnFastDrop4 { src_off }
            | VmOp::ReturnFastDrop8 { src_off } => bump(src_off),
            VmOp::Cold { idx } => match cold_ops[idx as usize] {
                ColdOp::LoadString { dst, .. }
                | ColdOp::LoadStrLit { dst, .. }
                | ColdOp::BuildOptionNone { dst }
                | ColdOp::LoadFunction { dst, .. }
                | ColdOp::CreateClosure { dst, .. } => bump(dst.byte_offset),
                ColdOp::TakeLocal { dst, local } | ColdOp::BorrowLocal { dst, local, .. } => {
                    bump(dst.byte_offset);
                    bump(plan.local_slots[local as usize].byte_offset);
                }
                ColdOp::InitLocal { local, src, .. } | ColdOp::StoreLocal { local, src } => {
                    bump(plan.local_slots[local as usize].byte_offset);
                    bump(src.byte_offset);
                }
                ColdOp::BindModuleLocal { local, .. } => {
                    bump(plan.local_slots[local as usize].byte_offset);
                }
                ColdOp::DropRegister { reg } => bump(reg.byte_offset),
                ColdOp::BorrowTemp { dst, src, .. }
                | ColdOp::Reborrow { dst, src, .. }
                | ColdOp::CoerceStr { dst, src }
                | ColdOp::CoerceSlice { dst, src, .. }
                | ColdOp::FollowRef { dst, src }
                | ColdOp::Deref { dst, src }
                | ColdOp::BuildOptionSome { dst, src, .. }
                | ColdOp::BuildResultOk { dst, src, .. }
                | ColdOp::BuildResultErr { dst, src, .. }
                | ColdOp::ProjectField { dst, src, .. }
                | ColdOp::ProjectElement { dst, src, .. }
                | ColdOp::IntoIterator { dst, src }
                | ColdOp::TryResult { dst, src } => {
                    bump(dst.byte_offset);
                    bump(src.byte_offset);
                }
                ColdOp::BindMethod { dst, receiver, .. } => {
                    bump(dst.byte_offset);
                    bump(receiver.byte_offset);
                }
                ColdOp::StoreDeref { ref_slot, src } => {
                    bump(ref_slot.byte_offset);
                    bump(src.byte_offset);
                }
                ColdOp::TakePlace { dst, place_idx }
                | ColdOp::BorrowPlace { dst, place_idx, .. } => {
                    bump(dst.byte_offset);
                    bump_place(&places[place_idx as usize], &mut bump);
                }
                ColdOp::StorePlace { place_idx, src } => {
                    bump(src.byte_offset);
                    bump_place(&places[place_idx as usize], &mut bump);
                }
                ColdOp::ConstructStruct { dst, args_idx }
                | ColdOp::ConstructEnum { dst, args_idx, .. }
                | ColdOp::BuildTuple { dst, args_idx }
                | ColdOp::BuildArray { dst, args_idx }
                | ColdOp::CallNative { dst, args_idx, .. }
                | ColdOp::CallImport { dst, args_idx, .. } => {
                    bump(dst.byte_offset);
                    for arg in &arg_lists[args_idx as usize] {
                        bump(arg.byte_offset);
                    }
                }
                ColdOp::BuildRepeatArray {
                    dst,
                    val,
                    count_off,
                } => {
                    bump(dst.byte_offset);
                    bump(val.byte_offset);
                    bump(count_off);
                }
                ColdOp::BuildRange { dst, start, end } => {
                    bump(dst.byte_offset);
                    bump(start.byte_offset);
                    bump(end.byte_offset);
                }
                ColdOp::ReadTag { dst_off, src, .. } => {
                    bump(dst_off);
                    bump(src.byte_offset);
                }
                ColdOp::UnaryFallback { dst, operand, .. } => {
                    bump(dst.byte_offset);
                    bump(operand.byte_offset);
                }
                ColdOp::BinaryFallback {
                    dst, left, right, ..
                } => {
                    bump(dst.byte_offset);
                    bump(left.byte_offset);
                    bump(right.byte_offset);
                }
            },
        }
    }
}

/// Returns `true` if `op` is a pure register-only instruction that cannot mutate locals,
/// transfer control, or read/write the byte range `[off, off + size)`.
fn is_pure_register_op_not_touching(op: VmOp, off: u32, size: u32) -> bool {
    match op {
        VmOp::Nop => true,
        VmOp::LoadImm8 { dst_off, .. } => !ranges_overlap(dst_off, 1, off, size),
        VmOp::LoadImm16 { dst_off, .. } => !ranges_overlap(dst_off, 2, off, size),
        VmOp::LoadImm32 { dst_off, .. } => !ranges_overlap(dst_off, 4, off, size),
        VmOp::LoadImm64 { dst_off, .. } => !ranges_overlap(dst_off, 8, off, size),
        VmOp::LoadImm128 { dst_off, .. } => !ranges_overlap(dst_off, 16, off, size),
        VmOp::Copy4 { dst_off, src_off }
        | VmOp::LoadFieldChecked4 {
            dst_off, src_off, ..
        } => !ranges_overlap(dst_off, 4, off, size) && !ranges_overlap(src_off, 4, off, size),
        VmOp::Copy8 { dst_off, src_off }
        | VmOp::LoadFieldChecked8 {
            dst_off, src_off, ..
        } => !ranges_overlap(dst_off, 8, off, size) && !ranges_overlap(src_off, 8, off, size),
        VmOp::CopyBitwise {
            dst_off,
            src_off,
            size: sz,
        } => !ranges_overlap(dst_off, sz, off, size) && !ranges_overlap(src_off, sz, off, size),
        VmOp::AddI32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::SubI32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::MulI32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::RemI32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::AddF32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::SubF32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::MulF32 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::DivF32 {
            dst_off,
            left_off,
            right_off,
        } => {
            !ranges_overlap(dst_off, 4, off, size)
                && !ranges_overlap(left_off, 4, off, size)
                && !ranges_overlap(right_off, 4, off, size)
        }
        VmOp::AddI32Imm {
            dst_off, left_off, ..
        }
        | VmOp::SubI32Imm {
            dst_off, left_off, ..
        }
        | VmOp::MulI32Imm {
            dst_off, left_off, ..
        }
        | VmOp::RemI32Imm {
            dst_off, left_off, ..
        } => !ranges_overlap(dst_off, 4, off, size) && !ranges_overlap(left_off, 4, off, size),
        VmOp::AddUsize {
            dst_off,
            left_off,
            right_off,
        } => {
            !ranges_overlap(dst_off, USIZE_BYTES, off, size)
                && !ranges_overlap(left_off, USIZE_BYTES, off, size)
                && !ranges_overlap(right_off, USIZE_BYTES, off, size)
        }
        VmOp::AddUsizeImm {
            dst_off, left_off, ..
        } => {
            !ranges_overlap(dst_off, USIZE_BYTES, off, size)
                && !ranges_overlap(left_off, USIZE_BYTES, off, size)
        }
        VmOp::AddF64 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::SubF64 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::MulF64 {
            dst_off,
            left_off,
            right_off,
        }
        | VmOp::DivF64 {
            dst_off,
            left_off,
            right_off,
        } => {
            !ranges_overlap(dst_off, 8, off, size)
                && !ranges_overlap(left_off, 8, off, size)
                && !ranges_overlap(right_off, 8, off, size)
        }
        _ => false,
    }
}
