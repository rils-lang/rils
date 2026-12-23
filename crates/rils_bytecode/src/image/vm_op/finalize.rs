//! Read-count analysis, branch/sink fusion, dead pure-Copy elimination, `Nop` compaction,
//! target validation, and basic-block `straight_line_steps` computation.

use crate::{
    mir::MirNumericUnaryKind,
    source::Span,
    types::{FloatType, IntegerType},
};

use super::{
    CallDirectData, CallDirectFastData, CallNativeRawData, CallValueData, ColdOp, CompiledPlace,
    CompiledPlaceStep, FastParamCopy, IterNextData, SlotRef, SwitchTable, VmOp,
    optimize::{USIZE_BYTES, pure_copy_size, ranges_overlap, read_count},
};
use crate::image::{BytecodeError, BytecodeFunction, FramePlan, LayoutTable, VmLayoutKind};

#[allow(clippy::too_many_arguments)]
pub(super) fn count_reads(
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
    counts: &mut [u32],
) {
    let mut add = |off: u32| {
        if let Some(entry) = counts.get_mut(off as usize) {
            *entry = entry.saturating_add(1);
        }
    };

    for &op in ops {
        match op {
            VmOp::Nop
            | VmOp::LoadImm8 { .. }
            | VmOp::LoadImm16 { .. }
            | VmOp::LoadImm32 { .. }
            | VmOp::LoadImm64 { .. }
            | VmOp::LoadImm128 { .. }
            | VmOp::LoadCapture4 { .. }
            | VmOp::LoadCapture8 { .. }
            | VmOp::DropLocal { .. }
            | VmOp::Jump { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnFastDropUnit
            | VmOp::MatchFail => {}
            VmOp::BorrowLocalFast { src_off, .. }
            | VmOp::MoveVmRef { src_off, .. }
            | VmOp::CloneVmRef { src_off, .. }
            | VmOp::CopyStrRef { src_off, .. }
            | VmOp::ProjectRefField { src_off, .. } => add(u32::from(src_off)),
            VmOp::DerefFieldCopy4 { ref_off, .. }
            | VmOp::DerefFieldCopy8 { ref_off, .. }
            | VmOp::ReadTagRefSum { ref_off, .. }
            | VmOp::ReadTagRefU32 { ref_off, .. }
            | VmOp::ReadRefField4 { ref_off, .. }
            | VmOp::ReadRefField8 { ref_off, .. } => {
                add(u32::from(ref_off));
            }
            VmOp::ReadTagSum { src_off, .. } | VmOp::StrSliceLen { src_off, .. } => add(src_off),
            VmOp::OptionUnwrapOr4 {
                opt_off, def_off, ..
            }
            | VmOp::OptionUnwrapOr8 {
                opt_off, def_off, ..
            } => {
                add(u32::from(opt_off));
                add(u32::from(def_off));
            }
            VmOp::VecGet4 {
                vec_off, idx_off, ..
            }
            | VmOp::VecGet8 {
                vec_off, idx_off, ..
            } => {
                add(u32::from(vec_off));
                add(u32::from(idx_off));
            }
            VmOp::DropVmRef { ref_off, .. } | VmOp::DropStrRef { ref_off, .. } => add(ref_off),
            VmOp::ConstructEnum1 {
                src_off,
                src_bit_and_size,
                ..
            } => {
                if (src_bit_and_size >> 12) != 0 {
                    add(u32::from(src_off));
                }
            }
            VmOp::StoreDerefFieldCopy4 {
                ref_off, src_off, ..
            }
            | VmOp::StoreDerefFieldCopy8 {
                ref_off, src_off, ..
            } => {
                add(u32::from(ref_off));
                add(u32::from(src_off));
            }
            VmOp::Copy4 { src_off, .. }
            | VmOp::Copy8 { src_off, .. }
            | VmOp::CopyBitwise { src_off, .. }
            | VmOp::LoadFieldChecked4 { src_off, .. }
            | VmOp::LoadFieldChecked8 { src_off, .. }
            | VmOp::StoreCapture4 { src_off, .. }
            | VmOp::StoreCapture8 { src_off, .. }
            | VmOp::NumUnary { src_off, .. }
            | VmOp::IntCast { src_off, .. }
            | VmOp::ReturnCopy4 { src_off }
            | VmOp::ReturnCopy8 { src_off }
            | VmOp::ReturnFastDrop4 { src_off }
            | VmOp::ReturnFastDrop8 { src_off } => add(src_off),
            VmOp::AddI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::SubI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::MulI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::RemI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LtI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LeI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::EqI32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::AddUsize {
                left_off,
                right_off,
                ..
            }
            | VmOp::LtUsize {
                left_off,
                right_off,
                ..
            }
            | VmOp::AddF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::SubF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::MulF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::DivF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LtF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LeF64 {
                left_off,
                right_off,
                ..
            }
            | VmOp::AddF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::SubF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::MulF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::DivF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LtF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::LeF32 {
                left_off,
                right_off,
                ..
            }
            | VmOp::IntBin {
                left_off,
                right_off,
                ..
            }
            | VmOp::FloatBin {
                left_off,
                right_off,
                ..
            }
            | VmOp::BranchLtI32 {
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
                add(left_off);
                add(right_off);
            }
            VmOp::AddI32Imm { left_off, .. }
            | VmOp::SubI32Imm { left_off, .. }
            | VmOp::MulI32Imm { left_off, .. }
            | VmOp::RemI32Imm { left_off, .. }
            | VmOp::AddUsizeImm { left_off, .. }
            | VmOp::RemUsizeImm { left_off, .. }
            | VmOp::BranchLtI32Imm { left_off, .. }
            | VmOp::BranchLeI32Imm { left_off, .. }
            | VmOp::BranchEqI32Imm { left_off, .. }
            | VmOp::BranchNeI32Imm { left_off, .. } => add(left_off),
            VmOp::Branch { cond_off, .. } | VmOp::BranchIfFalse { cond_off, .. } => add(cond_off),
            VmOp::SwitchTag { tag_off, .. } => add(tag_off),
            VmOp::IteratorNext { data_idx, .. } => {
                let data = iter_nexts[data_idx as usize];
                add(data.iter.byte_offset);
            }
            VmOp::CallDirect { call_idx } => {
                let data = call_directs[call_idx as usize];
                for arg in &arg_lists[data.args_idx as usize] {
                    add(arg.byte_offset);
                }
            }
            VmOp::CallDirectFast { call_idx } => {
                let call = fast_calls[call_idx as usize];
                let start = call.params_start as usize;
                let end = start + call.param_count as usize;
                for p in &fast_param_copies[start..end] {
                    add(p.src_off);
                }
            }
            VmOp::CallValue { call_idx } => {
                let data = call_values[call_idx as usize];
                if data.callee_local == u32::MAX {
                    add(data.callee.byte_offset);
                } else {
                    add(plan.local_slots[data.callee_local as usize].byte_offset);
                }
                for arg in &arg_lists[data.args_idx as usize] {
                    add(arg.byte_offset);
                }
            }
            VmOp::CallNativeRaw { call_idx } => {
                let data = raw_native_calls[call_idx as usize];
                for (i, arg) in arg_lists[data.args_idx as usize].iter().enumerate() {
                    if i == 0
                        && let Some(d) = data.direct_arg0
                    {
                        add(u32::from(d.src_off));
                    } else if i == 1
                        && let Some(d) = data.direct_arg1
                    {
                        add(u32::from(d.src_off));
                    } else {
                        add(arg.byte_offset);
                    }
                }
            }
            VmOp::Return { slot_idx } => {
                add(return_slots[slot_idx as usize].byte_offset);
            }
            VmOp::Cold { idx } => match cold_ops[idx as usize] {
                ColdOp::LoadString { .. }
                | ColdOp::LoadStrLit { .. }
                | ColdOp::TakeLocal { .. }
                | ColdOp::BindModuleLocal { .. }
                | ColdOp::BorrowLocal { .. }
                | ColdOp::BuildOptionNone { .. }
                | ColdOp::LoadFunction { .. }
                | ColdOp::CreateClosure { .. } => {}
                ColdOp::InitLocal { src, .. }
                | ColdOp::StoreLocal { src, .. }
                | ColdOp::BorrowTemp { src, .. }
                | ColdOp::Reborrow { src, .. }
                | ColdOp::CoerceStr { src, .. }
                | ColdOp::CoerceSlice { src, .. }
                | ColdOp::FollowRef { src, .. }
                | ColdOp::Deref { src, .. }
                | ColdOp::BuildOptionSome { src, .. }
                | ColdOp::BuildResultOk { src, .. }
                | ColdOp::BuildResultErr { src, .. }
                | ColdOp::TryResult { src, .. }
                | ColdOp::ReadTag { src, .. }
                | ColdOp::ProjectField { src, .. }
                | ColdOp::ProjectElement { src, .. }
                | ColdOp::IntoIterator { src, .. } => add(src.byte_offset),
                ColdOp::DropRegister { reg } => add(reg.byte_offset),
                ColdOp::StoreDeref { ref_slot, src } => {
                    add(ref_slot.byte_offset);
                    add(src.byte_offset);
                }
                ColdOp::TakePlace { place_idx, .. } | ColdOp::BorrowPlace { place_idx, .. } => {
                    count_place_reads(&places[place_idx as usize], &mut add);
                }
                ColdOp::StorePlace { place_idx, src } => {
                    count_place_reads(&places[place_idx as usize], &mut add);
                    add(src.byte_offset);
                }
                ColdOp::ConstructStruct { args_idx, .. }
                | ColdOp::ConstructEnum { args_idx, .. }
                | ColdOp::BuildTuple { args_idx, .. }
                | ColdOp::BuildArray { args_idx, .. }
                | ColdOp::CallNative { args_idx, .. }
                | ColdOp::CallImport { args_idx, .. } => {
                    for arg in &arg_lists[args_idx as usize] {
                        add(arg.byte_offset);
                    }
                }
                ColdOp::BuildRepeatArray { val, count_off, .. } => {
                    add(val.byte_offset);
                    add(count_off);
                }
                ColdOp::BuildRange { start, end, .. } => {
                    add(start.byte_offset);
                    add(end.byte_offset);
                }
                ColdOp::BindMethod { receiver, .. } => add(receiver.byte_offset),
                ColdOp::UnaryFallback { operand, .. } => add(operand.byte_offset),
                ColdOp::BinaryFallback { left, right, .. } => {
                    add(left.byte_offset);
                    add(right.byte_offset);
                }
            },
        }
    }
}

fn count_place_reads(place: &CompiledPlace, add: &mut impl FnMut(u32)) {
    for step in &place.steps {
        match step {
            CompiledPlaceStep::ArrayIndex { index_off, .. }
            | CompiledPlaceStep::SliceIndex { index_off, .. }
            | CompiledPlaceStep::MapIndex { index_off, .. }
            | CompiledPlaceStep::DynamicIndex { index_off } => add(*index_off),
            CompiledPlaceStep::DerefRef { .. }
            | CompiledPlaceStep::Field { .. }
            | CompiledPlaceStep::DynamicField { .. } => {}
        }
    }
}

fn prev_non_nop(ops: &[VmOp], is_leader: &[bool], pc: usize) -> Option<usize> {
    let mut cur = pc;
    while cur > 0 && !is_leader[cur] {
        cur -= 1;
        if !matches!(ops[cur], VmOp::Nop) {
            return Some(cur);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn pass_fuse_branches_and_sinks(
    ops: &mut [VmOp],
    is_leader: &[bool],
    pure_copy_sizes: &[u8],
    read_counts: &[u32],
    layouts: &LayoutTable,
    cold_ops: &[ColdOp],
    call_values: &mut [CallValueData],
    fast_calls: &mut [CallDirectFastData],
    raw_native_calls: &mut [CallNativeRawData],
    arg_lists: &[Box<[SlotRef]>],
) {
    let mut imm32: Vec<(u32, u32)> = Vec::new();
    let len = ops.len();
    let lookup_imm32 = |imm32: &[(u32, u32)], off: u32| -> Option<u32> {
        imm32.iter().find_map(|&(k, v)| (k == off).then_some(v))
    };

    for pc in 0..len {
        if is_leader[pc] {
            imm32.clear();
        }
        match ops[pc] {
            VmOp::Nop => {}
            VmOp::LoadImm32 { dst_off, val } => {
                imm32.retain(|&(k, _)| !ranges_overlap(k, 4, dst_off, 4));
                if pure_copy_size(pure_copy_sizes, dst_off) == 4 {
                    imm32.push((dst_off, val));
                }
            }
            VmOp::Branch {
                cond_off,
                then_target,
                else_target,
            } if then_target as usize == pc + 1 => {
                let mut fused = false;
                if pure_copy_size(pure_copy_sizes, cond_off) == 1
                    && read_count(read_counts, cond_off) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                {
                    let replacement = match ops[prev_idx] {
                        VmOp::LtI32 {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => Some(match lookup_imm32(&imm32, right_off) {
                            Some(val) => VmOp::BranchLtI32Imm {
                                left_off,
                                imm: val as i32,
                                false_target: else_target,
                            },
                            None => VmOp::BranchLtI32 {
                                left_off,
                                right_off,
                                false_target: else_target,
                            },
                        }),
                        VmOp::LeI32 {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => Some(match lookup_imm32(&imm32, right_off) {
                            Some(val) => VmOp::BranchLeI32Imm {
                                left_off,
                                imm: val as i32,
                                false_target: else_target,
                            },
                            None => VmOp::BranchLeI32 {
                                left_off,
                                right_off,
                                false_target: else_target,
                            },
                        }),
                        VmOp::EqI32 {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => {
                            Some(if let Some(val) = lookup_imm32(&imm32, right_off) {
                                VmOp::BranchEqI32Imm {
                                    left_off,
                                    imm: val as i32,
                                    false_target: else_target,
                                }
                            } else if let Some(val) = lookup_imm32(&imm32, left_off) {
                                VmOp::BranchEqI32Imm {
                                    left_off: right_off,
                                    imm: val as i32,
                                    false_target: else_target,
                                }
                            } else {
                                VmOp::BranchEqI32 {
                                    left_off,
                                    right_off,
                                    false_target: else_target,
                                }
                            })
                        }
                        VmOp::LtUsize {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => Some(VmOp::BranchLtUsize {
                            left_off,
                            right_off,
                            false_target: else_target,
                        }),
                        VmOp::LtF64 {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => Some(VmOp::BranchLtF64 {
                            left_off,
                            right_off,
                            false_target: else_target,
                        }),
                        VmOp::LtF32 {
                            dst_off,
                            left_off,
                            right_off,
                        } if dst_off == cond_off => Some(VmOp::BranchLtF32 {
                            left_off,
                            right_off,
                            false_target: else_target,
                        }),
                        _ => None,
                    };
                    if let Some(new_branch) = replacement {
                        ops[prev_idx] = VmOp::Nop;
                        ops[pc] = new_branch;
                        fused = true;
                    }
                }
                if !fused {
                    ops[pc] = VmOp::BranchIfFalse {
                        cond_off,
                        false_target: else_target,
                    };
                }
                imm32.clear();
            }
            VmOp::Branch {
                cond_off,
                then_target,
                else_target,
            } if else_target as usize == pc + 1 => {
                if pure_copy_size(pure_copy_sizes, cond_off) == 1
                    && read_count(read_counts, cond_off) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && let VmOp::EqI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } = ops[prev_idx]
                    && dst_off == cond_off
                {
                    let new_branch = if let Some(val) = lookup_imm32(&imm32, right_off) {
                        VmOp::BranchNeI32Imm {
                            left_off,
                            imm: val as i32,
                            false_target: then_target,
                        }
                    } else if let Some(val) = lookup_imm32(&imm32, left_off) {
                        VmOp::BranchNeI32Imm {
                            left_off: right_off,
                            imm: val as i32,
                            false_target: then_target,
                        }
                    } else {
                        VmOp::BranchNeI32 {
                            left_off,
                            right_off,
                            false_target: then_target,
                        }
                    };
                    ops[prev_idx] = VmOp::Nop;
                    ops[pc] = new_branch;
                }
                imm32.clear();
            }
            VmOp::CopyStrRef {
                dst_off,
                src_off,
                dst_bit_clone,
                src_bit,
            } => {
                if (dst_bit_clone & 0x8000) == 0
                    && read_count(read_counts, u32::from(src_off)) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && let VmOp::CopyStrRef {
                        dst_off: c_dst,
                        src_off: c_src,
                        dst_bit_clone: c_dst_bit_clone,
                        src_bit: c_src_bit,
                    } = ops[prev_idx]
                    && (c_dst_bit_clone & 0x8000) != 0
                    && c_dst == src_off
                    && (c_dst_bit_clone & 0x7FFF) == src_bit
                    && c_src != dst_off
                {
                    ops[prev_idx] = VmOp::Nop;
                    ops[pc] = VmOp::CopyStrRef {
                        dst_off,
                        src_off: c_src,
                        dst_bit_clone: 0x8000 | dst_bit_clone,
                        src_bit: c_src_bit,
                    };
                }
                imm32.retain(|&(k, _)| !ranges_overlap(k, 4, u32::from(dst_off), 24));
            }
            VmOp::StrSliceLen {
                dst_off,
                src_off,
                src_bit,
            } => {
                if src_bit != u32::MAX
                    && (src_bit & 0x8000_0000) == 0
                    && read_count(read_counts, src_off) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && let VmOp::CopyStrRef {
                        dst_off: c_dst,
                        src_off: c_src,
                        dst_bit_clone: c_dst_bit_clone,
                        src_bit: c_src_bit,
                    } = ops[prev_idx]
                    && (c_dst_bit_clone & 0x8000) != 0
                    && u32::from(c_dst) == src_off
                    && u32::from(c_dst_bit_clone & 0x7FFF) == src_bit
                {
                    ops[prev_idx] = VmOp::Nop;
                    ops[pc] = VmOp::StrSliceLen {
                        dst_off,
                        src_off: u32::from(c_src),
                        src_bit: 0x8000_0000 | u32::from(c_src_bit),
                    };
                }
                imm32.retain(|&(k, _)| !ranges_overlap(k, 4, dst_off, USIZE_BYTES));
            }
            VmOp::Copy4 { dst_off, src_off } => {
                if pure_copy_size(pure_copy_sizes, src_off) == 4
                    && read_count(read_counts, src_off) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && try_redirect_dst(
                        &mut ops[prev_idx],
                        src_off,
                        dst_off,
                        4,
                        layouts,
                        call_values,
                        fast_calls,
                        raw_native_calls,
                        arg_lists,
                    )
                {
                    ops[pc] = VmOp::Nop;
                }
                imm32.retain(|&(k, _)| !ranges_overlap(k, 4, dst_off, 4));
            }
            VmOp::Copy8 { dst_off, src_off } => {
                if pure_copy_size(pure_copy_sizes, src_off) == 8
                    && read_count(read_counts, src_off) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && try_redirect_dst(
                        &mut ops[prev_idx],
                        src_off,
                        dst_off,
                        8,
                        layouts,
                        call_values,
                        fast_calls,
                        raw_native_calls,
                        arg_lists,
                    )
                {
                    ops[pc] = VmOp::Nop;
                }
                imm32.retain(|&(k, _)| !ranges_overlap(k, 4, dst_off, 8));
            }
            VmOp::Cold { idx } => {
                if let ColdOp::IntoIterator { dst, src } = cold_ops[idx as usize]
                    && src.drop_bit_len == 1
                    && dst.drop_bit_len == 1
                    && matches!(
                        layouts.get(src.layout_id).kind,
                        VmLayoutKind::VmCursor { .. }
                    )
                    && matches!(
                        layouts.get(dst.layout_id).kind,
                        VmLayoutKind::VmCursor { .. }
                    )
                    && read_count(read_counts, src.byte_offset) == 1
                    && let Some(prev_idx) = prev_non_nop(ops, is_leader, pc)
                    && let VmOp::CallNativeRaw { call_idx } = ops[prev_idx]
                {
                    let call = &mut raw_native_calls[call_idx as usize];
                    if call.dst.byte_offset == src.byte_offset
                        && call.dst.drop_bit_start == src.drop_bit_start
                        && call.dst.drop_bit_len == 1
                    {
                        let cursor_sz = layouts.get(call.dst.layout_id).size.max(1);
                        let new_dst = dst.byte_offset;
                        let overlaps_arg = arg_lists[call.args_idx as usize]
                            .iter()
                            .enumerate()
                            .any(|(i, arg)| {
                                if i == 0
                                    && let Some(d) = call.direct_arg0
                                {
                                    return ranges_overlap(
                                        new_dst,
                                        cursor_sz,
                                        u32::from(d.src_off),
                                        16,
                                    );
                                }
                                if i == 1
                                    && let Some(d) = call.direct_arg1
                                {
                                    return ranges_overlap(
                                        new_dst,
                                        cursor_sz,
                                        u32::from(d.src_off),
                                        16,
                                    );
                                }
                                let arg_sz = layouts.get(arg.layout_id).size.max(1);
                                ranges_overlap(new_dst, cursor_sz, arg.byte_offset, arg_sz)
                            });
                        if !overlaps_arg {
                            call.dst.byte_offset = new_dst;
                            call.dst.drop_bit_start = dst.drop_bit_start;
                            ops[pc] = VmOp::Nop;
                        }
                    }
                }
                imm32.clear();
            }
            VmOp::DropLocal { .. }
            | VmOp::StoreDerefFieldCopy4 { .. }
            | VmOp::StoreDerefFieldCopy8 { .. }
            | VmOp::CallDirect { .. }
            | VmOp::CallDirectFast { .. }
            | VmOp::CallValue { .. }
            | VmOp::CallNativeRaw { .. }
            | VmOp::IteratorNext { .. }
            | VmOp::Jump { .. }
            | VmOp::Branch { .. }
            | VmOp::BranchIfFalse { .. }
            | VmOp::BranchLtI32 { .. }
            | VmOp::BranchLtI32Imm { .. }
            | VmOp::BranchLeI32 { .. }
            | VmOp::BranchLeI32Imm { .. }
            | VmOp::BranchEqI32 { .. }
            | VmOp::BranchEqI32Imm { .. }
            | VmOp::BranchNeI32 { .. }
            | VmOp::BranchNeI32Imm { .. }
            | VmOp::BranchLtUsize { .. }
            | VmOp::BranchLtF64 { .. }
            | VmOp::BranchLtF32 { .. }
            | VmOp::SwitchTag { .. }
            | VmOp::Return { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnCopy4 { .. }
            | VmOp::ReturnCopy8 { .. }
            | VmOp::ReturnFastDropUnit
            | VmOp::ReturnFastDrop4 { .. }
            | VmOp::ReturnFastDrop8 { .. }
            | VmOp::MatchFail => {
                imm32.clear();
            }
            other => {
                if let Some((w_off, w_size)) = written_range(other) {
                    imm32.retain(|&(k, _)| !ranges_overlap(k, 4, w_off, w_size));
                }
            }
        }
    }
}

/// If `op` produces a `width`-byte value directly into `old_dst`, rewrites its destination to `new_dst`.
#[allow(clippy::too_many_arguments)]
fn try_redirect_dst(
    op: &mut VmOp,
    old_dst: u32,
    new_dst: u32,
    width: u32,
    layouts: &LayoutTable,
    call_values: &mut [CallValueData],
    fast_calls: &mut [CallDirectFastData],
    raw_native_calls: &mut [CallNativeRawData],
    arg_lists: &[Box<[SlotRef]>],
) -> bool {
    match (op, width) {
        (VmOp::DerefFieldCopy4 { dst_off, .. }, 4)
        | (VmOp::DerefFieldCopy8 { dst_off, .. }, 8)
        | (VmOp::ReadRefField4 { dst_off, .. }, 4)
        | (VmOp::ReadRefField8 { dst_off, .. }, 8)
        | (VmOp::ReadTagRefSum { dst_off, .. }, 4)
        | (VmOp::ReadTagRefU32 { dst_off, .. }, 4)
        | (VmOp::OptionUnwrapOr4 { dst_off, .. }, 4)
        | (VmOp::OptionUnwrapOr8 { dst_off, .. }, 8)
        | (VmOp::VecGet4 { dst_off, .. }, 4)
        | (VmOp::VecGet8 { dst_off, .. }, 8)
            if u32::from(*dst_off) == old_dst =>
        {
            if let Ok(dst16) = u16::try_from(new_dst) {
                *dst_off = dst16;
                true
            } else {
                false
            }
        }
        (VmOp::ReadTagSum { dst_off, .. }, 4) if *dst_off == old_dst => {
            *dst_off = new_dst;
            true
        }
        (VmOp::StrSliceLen { dst_off, .. }, w) if w == USIZE_BYTES && *dst_off == old_dst => {
            *dst_off = new_dst;
            true
        }
        (VmOp::CallNativeRaw { call_idx }, w) => {
            let call = &mut raw_native_calls[*call_idx as usize];
            if call.dst.drop_bit_len == 0
                && call.dst.byte_offset == old_dst
                && layouts.get(call.dst.layout_id).size == w
            {
                let overlaps_arg =
                    arg_lists[call.args_idx as usize]
                        .iter()
                        .enumerate()
                        .any(|(i, arg)| {
                            if i == 0
                                && let Some(d) = call.direct_arg0
                            {
                                return ranges_overlap(new_dst, w, u32::from(d.src_off), 16);
                            }
                            if i == 1
                                && let Some(d) = call.direct_arg1
                            {
                                return ranges_overlap(new_dst, w, u32::from(d.src_off), 16);
                            }
                            let arg_sz = layouts.get(arg.layout_id).size.max(1);
                            ranges_overlap(new_dst, w, arg.byte_offset, arg_sz)
                        });
                if !overlaps_arg {
                    call.dst.byte_offset = new_dst;
                    return true;
                }
            }
            false
        }
        (VmOp::CallDirectFast { call_idx }, w) => {
            let call = &mut fast_calls[*call_idx as usize];
            if call.dst_off == old_dst && u32::from(call.ret_size) == w {
                call.dst_off = new_dst;
                true
            } else {
                false
            }
        }
        (VmOp::CallValue { call_idx }, w) => {
            let call = &mut call_values[*call_idx as usize];
            if call.dst.drop_bit_len == 0
                && call.dst.byte_offset == old_dst
                && layouts.get(call.dst.layout_id).size == w
            {
                call.dst.byte_offset = new_dst;
                true
            } else {
                false
            }
        }
        (VmOp::LoadImm32 { dst_off, .. }, 4)
        | (VmOp::LoadFieldChecked4 { dst_off, .. }, 4)
        | (VmOp::LoadCapture4 { dst_off, .. }, 4)
        | (VmOp::AddI32 { dst_off, .. }, 4)
        | (VmOp::SubI32 { dst_off, .. }, 4)
        | (VmOp::MulI32 { dst_off, .. }, 4)
        | (VmOp::RemI32 { dst_off, .. }, 4)
        | (VmOp::AddI32Imm { dst_off, .. }, 4)
        | (VmOp::SubI32Imm { dst_off, .. }, 4)
        | (VmOp::MulI32Imm { dst_off, .. }, 4)
        | (VmOp::RemI32Imm { dst_off, .. }, 4)
        | (VmOp::AddF32 { dst_off, .. }, 4)
        | (VmOp::SubF32 { dst_off, .. }, 4)
        | (VmOp::MulF32 { dst_off, .. }, 4)
        | (VmOp::DivF32 { dst_off, .. }, 4)
            if *dst_off == old_dst =>
        {
            *dst_off = new_dst;
            true
        }
        (VmOp::LoadImm64 { dst_off, .. }, 8)
        | (VmOp::LoadFieldChecked8 { dst_off, .. }, 8)
        | (VmOp::LoadCapture8 { dst_off, .. }, 8)
        | (VmOp::AddF64 { dst_off, .. }, 8)
        | (VmOp::SubF64 { dst_off, .. }, 8)
        | (VmOp::MulF64 { dst_off, .. }, 8)
        | (VmOp::DivF64 { dst_off, .. }, 8)
            if *dst_off == old_dst =>
        {
            *dst_off = new_dst;
            true
        }
        (VmOp::AddUsize { dst_off, .. }, w)
        | (VmOp::AddUsizeImm { dst_off, .. }, w)
        | (VmOp::RemUsizeImm { dst_off, .. }, w)
            if w == USIZE_BYTES && *dst_off == old_dst =>
        {
            *dst_off = new_dst;
            true
        }
        (op @ VmOp::Copy4 { .. }, 4) => {
            if let VmOp::Copy4 { dst_off, src_off } = *op
                && dst_off == old_dst
            {
                *op = if new_dst == src_off {
                    VmOp::Nop
                } else {
                    VmOp::Copy4 {
                        dst_off: new_dst,
                        src_off,
                    }
                };
                return true;
            }
            false
        }
        (op @ VmOp::Copy8 { .. }, 8) => {
            if let VmOp::Copy8 { dst_off, src_off } = *op
                && dst_off == old_dst
            {
                *op = if new_dst == src_off {
                    VmOp::Nop
                } else {
                    VmOp::Copy8 {
                        dst_off: new_dst,
                        src_off,
                    }
                };
                return true;
            }
            false
        }
        _ => false,
    }
}

/// Returns `Some(dst_off)` only for side-effect-free ops that can never trap.
pub(super) fn dead_eliminable_dst(op: VmOp) -> Option<u32> {
    match op {
        VmOp::LoadImm8 { dst_off, .. }
        | VmOp::LoadImm16 { dst_off, .. }
        | VmOp::LoadImm32 { dst_off, .. }
        | VmOp::LoadImm64 { dst_off, .. }
        | VmOp::LoadImm128 { dst_off, .. }
        | VmOp::Copy4 { dst_off, .. }
        | VmOp::Copy8 { dst_off, .. }
        | VmOp::CopyBitwise { dst_off, .. }
        | VmOp::LtI32 { dst_off, .. }
        | VmOp::LeI32 { dst_off, .. }
        | VmOp::EqI32 { dst_off, .. }
        | VmOp::LtUsize { dst_off, .. }
        | VmOp::AddF64 { dst_off, .. }
        | VmOp::SubF64 { dst_off, .. }
        | VmOp::MulF64 { dst_off, .. }
        | VmOp::LtF64 { dst_off, .. }
        | VmOp::LeF64 { dst_off, .. }
        | VmOp::AddF32 { dst_off, .. }
        | VmOp::SubF32 { dst_off, .. }
        | VmOp::MulF32 { dst_off, .. }
        | VmOp::LtF32 { dst_off, .. }
        | VmOp::LeF32 { dst_off, .. } => Some(dst_off),
        _ => None,
    }
}

pub(super) fn written_range(op: VmOp) -> Option<(u32, u32)> {
    match op {
        VmOp::LoadImm8 { dst_off, .. }
        | VmOp::LtI32 { dst_off, .. }
        | VmOp::LeI32 { dst_off, .. }
        | VmOp::EqI32 { dst_off, .. }
        | VmOp::LtUsize { dst_off, .. }
        | VmOp::LtF64 { dst_off, .. }
        | VmOp::LeF64 { dst_off, .. }
        | VmOp::LtF32 { dst_off, .. }
        | VmOp::LeF32 { dst_off, .. } => Some((dst_off, 1)),
        VmOp::LoadImm16 { dst_off, .. } => Some((dst_off, 2)),
        VmOp::LoadImm32 { dst_off, .. }
        | VmOp::Copy4 { dst_off, .. }
        | VmOp::LoadFieldChecked4 { dst_off, .. }
        | VmOp::LoadCapture4 { dst_off, .. }
        | VmOp::AddI32 { dst_off, .. }
        | VmOp::SubI32 { dst_off, .. }
        | VmOp::MulI32 { dst_off, .. }
        | VmOp::RemI32 { dst_off, .. }
        | VmOp::AddI32Imm { dst_off, .. }
        | VmOp::SubI32Imm { dst_off, .. }
        | VmOp::MulI32Imm { dst_off, .. }
        | VmOp::RemI32Imm { dst_off, .. }
        | VmOp::AddF32 { dst_off, .. }
        | VmOp::SubF32 { dst_off, .. }
        | VmOp::MulF32 { dst_off, .. }
        | VmOp::DivF32 { dst_off, .. } => Some((dst_off, 4)),
        VmOp::LoadImm64 { dst_off, .. }
        | VmOp::Copy8 { dst_off, .. }
        | VmOp::LoadFieldChecked8 { dst_off, .. }
        | VmOp::LoadCapture8 { dst_off, .. }
        | VmOp::AddF64 { dst_off, .. }
        | VmOp::SubF64 { dst_off, .. }
        | VmOp::MulF64 { dst_off, .. }
        | VmOp::DivF64 { dst_off, .. } => Some((dst_off, 8)),
        VmOp::AddUsize { dst_off, .. }
        | VmOp::AddUsizeImm { dst_off, .. }
        | VmOp::RemUsizeImm { dst_off, .. }
        | VmOp::StrSliceLen { dst_off, .. } => Some((dst_off, USIZE_BYTES)),
        VmOp::DerefFieldCopy4 { dst_off, .. }
        | VmOp::ReadTagRefSum { dst_off, .. }
        | VmOp::ReadTagRefU32 { dst_off, .. }
        | VmOp::ReadRefField4 { dst_off, .. }
        | VmOp::OptionUnwrapOr4 { dst_off, .. }
        | VmOp::VecGet4 { dst_off, .. } => Some((u32::from(dst_off), 4)),
        VmOp::DerefFieldCopy8 { dst_off, .. }
        | VmOp::ReadRefField8 { dst_off, .. }
        | VmOp::OptionUnwrapOr8 { dst_off, .. }
        | VmOp::VecGet8 { dst_off, .. } => Some((u32::from(dst_off), 8)),
        VmOp::ReadTagSum { dst_off, .. } => Some((dst_off, 4)),
        VmOp::BorrowLocalFast { dst_off, .. }
        | VmOp::MoveVmRef { dst_off, .. }
        | VmOp::CloneVmRef { dst_off, .. }
        | VmOp::ProjectRefField { dst_off, .. } => Some((u32::from(dst_off), 16)),
        VmOp::CopyStrRef { dst_off, .. } => Some((u32::from(dst_off), 24)),
        VmOp::LoadImm128 { dst_off, .. } => Some((dst_off, 16)),
        VmOp::CopyBitwise { dst_off, size, .. } => Some((dst_off, size)),
        VmOp::IntBin { dst_off, kind, .. } => Some((dst_off, int_size(kind))),
        VmOp::FloatBin { dst_off, kind, .. } => Some((dst_off, float_size(kind))),
        VmOp::NumUnary { dst_off, kind, .. } => Some((dst_off, unary_kind_size(kind))),
        VmOp::IntCast {
            dst_off, target, ..
        } => Some((dst_off, int_size(target))),
        _ => None,
    }
}

pub(super) fn compact_nops(
    ops: &mut Vec<VmOp>,
    spans: &mut Vec<Span>,
    switch_tables: &mut [SwitchTable],
) {
    let old_len = ops.len();
    let mut remap = Vec::with_capacity(old_len);
    let mut new_pc = 0u32;
    for &op in ops.iter() {
        remap.push(new_pc);
        if !matches!(op, VmOp::Nop) {
            new_pc += 1;
        }
    }

    if new_pc as usize == old_len {
        return;
    }

    let mut new_ops = Vec::with_capacity(new_pc as usize);
    let mut new_spans = Vec::with_capacity(new_pc as usize);
    for (op, span) in ops.drain(..).zip(spans.drain(..)) {
        if !matches!(op, VmOp::Nop) {
            new_ops.push(op);
            new_spans.push(span);
        }
    }

    let new_len = new_ops.len() as u32;
    let map_target = |t: u32| -> u32 { remap.get(t as usize).copied().unwrap_or(new_len) };

    for op in &mut new_ops {
        match op {
            VmOp::Jump { target } => *target = map_target(*target),
            VmOp::Branch {
                then_target,
                else_target,
                ..
            } => {
                *then_target = map_target(*then_target);
                *else_target = map_target(*else_target);
            }
            VmOp::BranchIfFalse { false_target, .. }
            | VmOp::BranchLtI32 { false_target, .. }
            | VmOp::BranchLtI32Imm { false_target, .. }
            | VmOp::BranchLeI32 { false_target, .. }
            | VmOp::BranchLeI32Imm { false_target, .. }
            | VmOp::BranchEqI32 { false_target, .. }
            | VmOp::BranchEqI32Imm { false_target, .. }
            | VmOp::BranchNeI32 { false_target, .. }
            | VmOp::BranchNeI32Imm { false_target, .. }
            | VmOp::BranchLtUsize { false_target, .. }
            | VmOp::BranchLtF64 { false_target, .. }
            | VmOp::BranchLtF32 { false_target, .. } => {
                *false_target = map_target(*false_target);
            }
            VmOp::SwitchTag { default, .. } => {
                *default = map_target(*default);
            }
            VmOp::IteratorNext {
                some_target,
                none_target,
                ..
            } => {
                *some_target = map_target(*some_target);
                *none_target = map_target(*none_target);
            }
            _ => {}
        }
    }

    for table in switch_tables.iter_mut() {
        table.remap_targets(map_target);
    }

    *ops = new_ops;
    *spans = new_spans;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_and_compute_steps(
    function: &BytecodeFunction,
    ops: &[VmOp],
    cold_ops: &[ColdOp],
    fast_calls: &[CallDirectFastData],
    call_values: &[CallValueData],
    raw_native_calls: &[CallNativeRawData],
    places: &[CompiledPlace],
    switch_tables: &[SwitchTable],
) -> Result<Box<[u32]>, BytecodeError> {
    let len = ops.len();
    if len == 0 {
        return Err(BytecodeError::new(
            format!(
                "function `{}` compacted to an empty op stream",
                function.name
            ),
            function.span,
        ));
    }
    let check_target = |target: u32| -> Result<(), BytecodeError> {
        if (target as usize) >= len {
            return Err(BytecodeError::new(
                format!(
                    "compiled jump target {target} out of bounds in `{}`",
                    function.name
                ),
                function.span,
            ));
        }
        Ok(())
    };

    for &op in ops {
        match op {
            VmOp::Jump { target } => check_target(target)?,
            VmOp::Branch {
                then_target,
                else_target,
                ..
            } => {
                check_target(then_target)?;
                check_target(else_target)?;
            }
            VmOp::BranchIfFalse { false_target, .. }
            | VmOp::BranchLtI32 { false_target, .. }
            | VmOp::BranchLtI32Imm { false_target, .. }
            | VmOp::BranchLeI32 { false_target, .. }
            | VmOp::BranchLeI32Imm { false_target, .. }
            | VmOp::BranchEqI32 { false_target, .. }
            | VmOp::BranchEqI32Imm { false_target, .. }
            | VmOp::BranchNeI32 { false_target, .. }
            | VmOp::BranchNeI32Imm { false_target, .. }
            | VmOp::BranchLtUsize { false_target, .. }
            | VmOp::BranchLtF64 { false_target, .. }
            | VmOp::BranchLtF32 { false_target, .. } => check_target(false_target)?,
            VmOp::SwitchTag {
                table_idx, default, ..
            } => {
                check_target(default)?;
                let mut oob: Option<u32> = None;
                switch_tables[table_idx as usize].for_each_target(|target| {
                    if (target as usize) >= len && oob.is_none() {
                        oob = Some(target);
                    }
                });
                if let Some(target) = oob {
                    check_target(target)?;
                }
            }
            VmOp::IteratorNext {
                some_target,
                none_target,
                ..
            } => {
                check_target(some_target)?;
                check_target(none_target)?;
            }
            VmOp::Cold { idx } if (idx as usize) >= cold_ops.len() => {
                return Err(BytecodeError::new(
                    format!("cold op index {idx} out of bounds in `{}`", function.name),
                    function.span,
                ));
            }
            VmOp::ReadTagRefSum { cold_idx, .. }
            | VmOp::ReadTagRefU32 { cold_idx, .. }
            | VmOp::ProjectRefField { cold_idx, .. }
            | VmOp::ReadRefField4 { cold_idx, .. }
            | VmOp::ReadRefField8 { cold_idx, .. }
                if usize::from(cold_idx) >= cold_ops.len() =>
            {
                return Err(BytecodeError::new(
                    format!(
                        "fallback cold op index {cold_idx} out of bounds in `{}`",
                        function.name
                    ),
                    function.span,
                ));
            }
            VmOp::CallDirectFast { call_idx } if (call_idx as usize) >= fast_calls.len() => {
                return Err(BytecodeError::new(
                    format!(
                        "fast call index {call_idx} out of bounds in `{}`",
                        function.name
                    ),
                    function.span,
                ));
            }
            VmOp::CallValue { call_idx } if (call_idx as usize) >= call_values.len() => {
                return Err(BytecodeError::new(
                    format!(
                        "call value index {call_idx} out of bounds in `{}`",
                        function.name
                    ),
                    function.span,
                ));
            }
            VmOp::DerefFieldCopy4 { place_idx, .. }
            | VmOp::DerefFieldCopy8 { place_idx, .. }
            | VmOp::StoreDerefFieldCopy4 { place_idx, .. }
            | VmOp::StoreDerefFieldCopy8 { place_idx, .. }
                if place_idx != u16::MAX && usize::from(place_idx) >= places.len() =>
            {
                return Err(BytecodeError::new(
                    format!(
                        "deref place index {place_idx} out of bounds in `{}`",
                        function.name
                    ),
                    function.span,
                ));
            }
            _ => {}
        }
    }

    if !matches!(
        ops[len - 1],
        VmOp::Jump { .. }
            | VmOp::Branch { .. }
            | VmOp::SwitchTag { .. }
            | VmOp::IteratorNext { .. }
            | VmOp::Return { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnCopy4 { .. }
            | VmOp::ReturnCopy8 { .. }
            | VmOp::ReturnFastDropUnit
            | VmOp::ReturnFastDrop4 { .. }
            | VmOp::ReturnFastDrop8 { .. }
            | VmOp::MatchFail
    ) {
        return Err(BytecodeError::new(
            format!(
                "compiled function `{}` does not end with an unconditional terminator",
                function.name
            ),
            function.span,
        ));
    }

    let mut steps = vec![1u32; len];
    for pc in (0..len).rev() {
        let is_boundary = match ops[pc] {
            VmOp::Jump { .. }
            | VmOp::Branch { .. }
            | VmOp::BranchIfFalse { .. }
            | VmOp::BranchLtI32 { .. }
            | VmOp::BranchLtI32Imm { .. }
            | VmOp::BranchLeI32 { .. }
            | VmOp::BranchLeI32Imm { .. }
            | VmOp::BranchEqI32 { .. }
            | VmOp::BranchEqI32Imm { .. }
            | VmOp::BranchNeI32 { .. }
            | VmOp::BranchNeI32Imm { .. }
            | VmOp::BranchLtUsize { .. }
            | VmOp::BranchLtF64 { .. }
            | VmOp::BranchLtF32 { .. }
            | VmOp::SwitchTag { .. }
            | VmOp::IteratorNext { .. }
            | VmOp::CallDirect { .. }
            | VmOp::CallDirectFast { .. }
            | VmOp::CallValue { .. }
            | VmOp::Return { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnCopy4 { .. }
            | VmOp::ReturnCopy8 { .. }
            | VmOp::ReturnFastDropUnit
            | VmOp::ReturnFastDrop4 { .. }
            | VmOp::ReturnFastDrop8 { .. }
            | VmOp::MatchFail => true,
            VmOp::CallNativeRaw { call_idx } => !raw_native_calls[call_idx as usize].is_leaf,
            VmOp::Cold { idx } => cold_ops[idx as usize].is_step_boundary(),
            _ => false,
        };
        if !is_boundary && pc + 1 < len {
            steps[pc] = steps[pc + 1].saturating_add(1);
        }
    }
    Ok(steps.into_boxed_slice())
}

#[inline]
pub(super) const fn int_size(kind: IntegerType) -> u32 {
    match kind {
        IntegerType::I8 | IntegerType::U8 => 1,
        IntegerType::I16 | IntegerType::U16 => 2,
        IntegerType::I32 | IntegerType::U32 => 4,
        IntegerType::I64 | IntegerType::U64 => 8,
        IntegerType::I128 | IntegerType::U128 => 16,
        IntegerType::Isize | IntegerType::Usize => USIZE_BYTES,
    }
}

#[inline]
pub(super) const fn float_size(kind: FloatType) -> u32 {
    match kind {
        FloatType::F32 => 4,
        FloatType::F64 => 8,
    }
}

#[inline]
pub(super) const fn unary_kind_size(kind: MirNumericUnaryKind) -> u32 {
    match kind {
        MirNumericUnaryKind::Bool => 1,
        MirNumericUnaryKind::Integer(i) => int_size(i),
        MirNumericUnaryKind::Float(f) => float_size(f),
    }
}
