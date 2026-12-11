//! Link-time intra-block forwarding, immediate fusion, and optimization pipeline orchestration.

use crate::{ast::BinaryOp, source::Span, types::IntegerType};

use super::{
    CallDirectData, CallDirectFastData, CallNativeRawData, CallValueData, ColdOp, CompiledPlace,
    CompiledPlaceStep, FastParamCopy, IterNextData, SlotRef, SwitchTable, VmOp,
    direct_borrows::pass_fuse_direct_native_borrows,
    finalize::{
        compact_nops, count_reads, dead_eliminable_dst, float_size, int_size,
        pass_fuse_branches_and_sinks, unary_kind_size, validate_and_compute_steps,
    },
    peephole::{pass_fuse_local_deref_and_call_value, pass_fuse_ref_projections_and_scrutinee},
};
use crate::image::{
    BytecodeError, BytecodeFunction, FramePlan, Instruction, LayoutTable, LocalStorageKind,
    raw_native::RawNativePlan,
};

pub(super) const USIZE_BYTES: u32 = std::mem::size_of::<usize>() as u32;

/// Optimizes a compiled function's `VmOp` stream, compacts `Nop`s, validates all control-flow targets,
/// and computes exact per-PC `straight_line_steps` for basic-block step accounting.
#[allow(clippy::too_many_arguments)]
pub(super) fn optimize_and_finalize(
    function: &BytecodeFunction,
    plan: &FramePlan,
    layouts: &LayoutTable,
    ops: &mut Vec<VmOp>,
    spans: &mut Vec<Span>,
    cold_ops: &[ColdOp],
    call_directs: &mut [CallDirectData],
    call_values: &mut [CallValueData],
    fast_calls: &mut [CallDirectFastData],
    fast_param_copies: &mut [FastParamCopy],
    raw_native_calls: &mut [CallNativeRawData],
    raw_natives: &[RawNativePlan],
    iter_nexts: &[IterNextData],
    return_slots: &mut [SlotRef],
    arg_lists: &mut [Box<[SlotRef]>],
    switch_tables: &mut [SwitchTable],
    places: &mut [CompiledPlace],
) -> Result<Box<[u32]>, BytecodeError> {
    if ops.is_empty() {
        return Err(BytecodeError::new(
            format!(
                "function `{}` has an empty instruction stream",
                function.name
            ),
            function.span,
        ));
    }

    let frame_len = plan.total_bytes as usize;
    let pure_copy_sizes = collect_pure_copy_sizes(function, plan, layouts, frame_len);
    let is_leader = compute_leaders(ops, switch_tables);

    // Pass 0a: fuse `TakeLocal/CloneVmRef(&Copy) + Deref` and `TakeLocal(Callable) + ... + CallValue`.
    pass_fuse_local_deref_and_call_value(ops, &is_leader, plan, layouts, cold_ops, call_values);

    // Pass 0b: fuse zero-borrow match projections (`ReadRefField4/8`) and elide synthetic scrutinee copies.
    pass_fuse_ref_projections_and_scrutinee(
        ops,
        &is_leader,
        plan,
        layouts,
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
    );

    // Pass 0c: fuse ephemeral `BorrowLocalFast` into leaf `CallNativeRaw` receiver/key args.
    pass_fuse_direct_native_borrows(
        ops,
        &is_leader,
        plan,
        layouts,
        cold_ops,
        call_directs,
        call_values,
        fast_calls,
        fast_param_copies,
        raw_native_calls,
        raw_natives,
        iter_nexts,
        return_slots,
        arg_lists,
        places,
    );

    // Pass 1: intra-block Copy4/Copy8, capture & immediate forwarding + immediate arithmetic fusion.
    pass_forward_and_fuse_imm(
        ops,
        &is_leader,
        &pure_copy_sizes,
        layouts,
        cold_ops,
        call_directs,
        call_values,
        fast_calls,
        fast_param_copies,
        raw_native_calls,
        return_slots,
        arg_lists,
        places,
    );

    // Pass 2: compare-branch fusion and single-use sink-to-local fusion.
    let mut read_counts = vec![0u32; frame_len];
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
    pass_fuse_branches_and_sinks(
        ops,
        &is_leader,
        &pure_copy_sizes,
        &read_counts,
        layouts,
        cold_ops,
        call_values,
        fast_calls,
        raw_native_calls,
        arg_lists,
    );

    // Pass 3: dead side-effect-free pure-Copy register store elimination (fixed point).
    for _ in 0..4 {
        read_counts.fill(0);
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
        let mut changed = false;
        for op in ops.iter_mut() {
            if let Some(dst_off) = dead_eliminable_dst(*op)
                && pure_copy_size(&pure_copy_sizes, dst_off) != 0
                && read_count(&read_counts, dst_off) == 0
            {
                *op = VmOp::Nop;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Pass 4: Nop compaction and lockstep span/target remapping.
    compact_nops(ops, spans, switch_tables);

    // Pass 5: target/fallthrough validation and straight-line basic-block step counts.
    validate_and_compute_steps(
        function,
        ops,
        cold_ops,
        fast_calls,
        call_values,
        raw_native_calls,
        places,
        switch_tables,
    )
}

#[inline]
pub(super) fn pure_copy_size(pure_copy_sizes: &[u8], off: u32) -> u32 {
    pure_copy_sizes.get(off as usize).copied().unwrap_or(0) as u32
}

#[inline]
pub(super) fn read_count(read_counts: &[u32], off: u32) -> u32 {
    read_counts.get(off as usize).copied().unwrap_or(0)
}

/// Identifies register byte offsets that belong exclusively to trivial Copy registers
/// (never dropped, never iterators, never `BorrowTemporary` sources, never overlapping locals).
/// Returns a flat table indexed by `byte_offset` storing the register byte size (`0` = ineligible).
fn collect_pure_copy_sizes(
    function: &BytecodeFunction,
    plan: &FramePlan,
    layouts: &LayoutTable,
    frame_len: usize,
) -> Vec<u8> {
    let mut iterator_regs = vec![false; function.register_count];
    let mut temp_source_regs = vec![false; function.register_count];
    let mut used_regs = vec![false; function.register_count];
    for item in &function.instructions {
        item.instruction.visit_non_drop_registers(|r| {
            if let Some(slot) = used_regs.get_mut(r) {
                *slot = true;
            }
        });
        match &item.instruction {
            Instruction::BorrowTemporary { source, .. } => {
                if let Some(slot) = temp_source_regs.get_mut(*source) {
                    *slot = true;
                }
            }
            Instruction::IntoIterator { destination, .. } => {
                if let Some(slot) = iterator_regs.get_mut(*destination) {
                    *slot = true;
                }
            }
            Instruction::IteratorNext { iterator, .. } => {
                if let Some(slot) = iterator_regs.get_mut(*iterator) {
                    *slot = true;
                }
            }
            _ => {}
        }
    }

    let local_ranges: Vec<(u32, u32)> = plan
        .local_slots
        .iter()
        .map(|slot| {
            let size = match slot.storage_kind {
                LocalStorageKind::Captured => std::mem::size_of::<usize>() as u32,
                LocalStorageKind::ModuleSlot => std::mem::size_of::<u32>() as u32,
                LocalStorageKind::Inline => layouts.get(slot.layout_id).size,
            };
            (slot.byte_offset, size)
        })
        .collect();

    let mut pure = vec![0u8; frame_len];
    for (idx, slot) in plan.register_slots.iter().enumerate() {
        if !used_regs[idx] || slot.drop_bit_len != 0 || iterator_regs[idx] || temp_source_regs[idx]
        {
            continue;
        }
        let layout = layouts.get(slot.layout_id);
        if !layout.is_bitwise_copy() || layout.size == 0 || layout.size > 16 {
            continue;
        }
        let overlaps_local = local_ranges
            .iter()
            .any(|&(l_off, l_size)| ranges_overlap(slot.byte_offset, layout.size, l_off, l_size));
        if !overlaps_local && let Some(entry) = pure.get_mut(slot.byte_offset as usize) {
            *entry = layout.size as u8;
        }
    }
    pure
}

#[inline]
pub(super) fn ranges_overlap(a_off: u32, a_size: u32, b_off: u32, b_size: u32) -> bool {
    if a_size == 0 || b_size == 0 {
        return false;
    }
    let a_end = a_off.saturating_add(a_size);
    let b_end = b_off.saturating_add(b_size);
    a_off < b_end && b_off < a_end
}

fn compute_leaders(ops: &[VmOp], switch_tables: &[SwitchTable]) -> Vec<bool> {
    let len = ops.len();
    let mut leaders = vec![false; len];
    if len == 0 {
        return leaders;
    }
    leaders[0] = true;
    let mut mark = |pc: usize| {
        if pc < len {
            leaders[pc] = true;
        }
    };
    for (pc, &op) in ops.iter().enumerate() {
        match op {
            VmOp::Jump { target } => {
                mark(target as usize);
                mark(pc + 1);
            }
            VmOp::Branch {
                then_target,
                else_target,
                ..
            } => {
                mark(then_target as usize);
                mark(else_target as usize);
                mark(pc + 1);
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
                mark(false_target as usize);
                mark(pc + 1);
            }
            VmOp::SwitchTag {
                table_idx, default, ..
            } => {
                mark(default as usize);
                switch_tables[table_idx as usize].for_each_target(|target| {
                    mark(target as usize);
                });
                mark(pc + 1);
            }
            VmOp::IteratorNext {
                some_target,
                none_target,
                ..
            } => {
                mark(some_target as usize);
                mark(none_target as usize);
                mark(pc + 1);
            }
            VmOp::Return { .. }
            | VmOp::ReturnUnit
            | VmOp::ReturnCopy4 { .. }
            | VmOp::ReturnCopy8 { .. }
            | VmOp::ReturnFastDropUnit
            | VmOp::ReturnFastDrop4 { .. }
            | VmOp::ReturnFastDrop8 { .. }
            | VmOp::MatchFail => {
                mark(pc + 1);
            }
            _ => {}
        }
    }
    leaders
}

#[inline]
fn invalidate_block_state(
    copy_src: &mut Vec<(u32, u32, u32)>,
    imm32: &mut Vec<(u32, u32)>,
    imm64: &mut Vec<(u32, u64)>,
    cap_src: &mut Vec<(u32, u32, u32)>,
    write_off: u32,
    write_size: u32,
) {
    if write_size == 0 {
        return;
    }
    copy_src.retain(|&(dst, src, width)| {
        !ranges_overlap(dst, width, write_off, write_size)
            && !ranges_overlap(src, width, write_off, write_size)
    });
    imm32.retain(|&(dst, _)| !ranges_overlap(dst, 4, write_off, write_size));
    imm64.retain(|&(dst, _)| !ranges_overlap(dst, 8, write_off, write_size));
    cap_src.retain(|&(_, src, width)| !ranges_overlap(src, width, write_off, write_size));
}

#[inline]
fn resolve_copy(copy_src: &[(u32, u32, u32)], off: u32, width: u32) -> u32 {
    for &(dst, src, w) in copy_src {
        if dst == off && w == width {
            return src;
        }
    }
    off
}

#[inline]
fn lookup_imm32(imm32: &[(u32, u32)], off: u32) -> Option<u32> {
    for &(dst, val) in imm32 {
        if dst == off {
            return Some(val);
        }
    }
    None
}

#[inline]
fn lookup_imm64(imm64: &[(u32, u64)], off: u32) -> Option<u64> {
    for &(dst, val) in imm64 {
        if dst == off {
            return Some(val);
        }
    }
    None
}

#[inline]
fn lookup_usize_imm_u32(imm32: &[(u32, u32)], imm64: &[(u32, u64)], off: u32) -> Option<u32> {
    if USIZE_BYTES == 4 {
        lookup_imm32(imm32, off)
    } else {
        lookup_imm64(imm64, off).and_then(|v| u32::try_from(v).ok())
    }
}

#[allow(clippy::too_many_arguments)]
fn pass_forward_and_fuse_imm(
    ops: &mut [VmOp],
    is_leader: &[bool],
    pure_copy_sizes: &[u8],
    layouts: &LayoutTable,
    cold_ops: &[ColdOp],
    call_directs: &mut [CallDirectData],
    call_values: &[CallValueData],
    fast_calls: &[CallDirectFastData],
    fast_param_copies: &mut [FastParamCopy],
    raw_native_calls: &[CallNativeRawData],
    return_slots: &mut [SlotRef],
    arg_lists: &mut [Box<[SlotRef]>],
    places: &mut [CompiledPlace],
) {
    let mut copy_src: Vec<(u32, u32, u32)> = Vec::new();
    let mut imm32: Vec<(u32, u32)> = Vec::new();
    let mut imm64: Vec<(u32, u64)> = Vec::new();
    let mut cap_src: Vec<(u32, u32, u32)> = Vec::new();

    for (pc, op) in ops.iter_mut().enumerate() {
        if is_leader[pc] {
            copy_src.clear();
            imm32.clear();
            imm64.clear();
            cap_src.clear();
        }
        match *op {
            VmOp::Nop => {}
            VmOp::LoadImm8 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::LoadImm16 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    2,
                );
            }
            VmOp::LoadImm32 { dst_off, val } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
                if pure_copy_size(pure_copy_sizes, dst_off) == 4 {
                    imm32.push((dst_off, val));
                }
            }
            VmOp::LoadImm64 { dst_off, val } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
                if pure_copy_size(pure_copy_sizes, dst_off) == 8 {
                    imm64.push((dst_off, val));
                }
            }
            VmOp::LoadImm128 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    16,
                );
            }
            VmOp::Copy4 { dst_off, src_off } => {
                if let Some(val) = lookup_imm32(&imm32, src_off) {
                    *op = VmOp::LoadImm32 { dst_off, val };
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        4,
                    );
                    if pure_copy_size(pure_copy_sizes, dst_off) == 4 {
                        imm32.push((dst_off, val));
                    }
                } else {
                    let real_src = resolve_copy(&copy_src, src_off, 4);
                    if dst_off == real_src {
                        *op = VmOp::Nop;
                    } else {
                        *op = VmOp::Copy4 {
                            dst_off,
                            src_off: real_src,
                        };
                        invalidate_block_state(
                            &mut copy_src,
                            &mut imm32,
                            &mut imm64,
                            &mut cap_src,
                            dst_off,
                            4,
                        );
                        if pure_copy_size(pure_copy_sizes, dst_off) == 4 {
                            copy_src.push((dst_off, real_src, 4));
                        }
                    }
                }
            }
            VmOp::Copy8 { dst_off, src_off } => {
                if let Some(val) = lookup_imm64(&imm64, src_off) {
                    *op = VmOp::LoadImm64 { dst_off, val };
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        8,
                    );
                    if pure_copy_size(pure_copy_sizes, dst_off) == 8 {
                        imm64.push((dst_off, val));
                    }
                } else {
                    let real_src = resolve_copy(&copy_src, src_off, 8);
                    if dst_off == real_src {
                        *op = VmOp::Nop;
                    } else {
                        *op = VmOp::Copy8 {
                            dst_off,
                            src_off: real_src,
                        };
                        invalidate_block_state(
                            &mut copy_src,
                            &mut imm32,
                            &mut imm64,
                            &mut cap_src,
                            dst_off,
                            8,
                        );
                        if pure_copy_size(pure_copy_sizes, dst_off) == 8 {
                            copy_src.push((dst_off, real_src, 8));
                        }
                    }
                }
            }
            VmOp::CopyBitwise {
                dst_off,
                src_off,
                size,
            } => {
                let real_src = resolve_copy(&copy_src, src_off, size);
                if dst_off == real_src {
                    *op = VmOp::Nop;
                } else {
                    *op = VmOp::CopyBitwise {
                        dst_off,
                        src_off: real_src,
                        size,
                    };
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        size,
                    );
                }
            }
            VmOp::LoadFieldChecked4 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::LoadFieldChecked8 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
            }
            VmOp::LoadCapture4 {
                dst_off, cap_off, ..
            } => {
                if let Some(&(_, src_off, _)) =
                    cap_src.iter().find(|&&(c, _, w)| c == cap_off && w == 4)
                {
                    *op = VmOp::Copy4 { dst_off, src_off };
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        4,
                    );
                    if pure_copy_size(pure_copy_sizes, dst_off) == 4 && dst_off != src_off {
                        copy_src.push((dst_off, src_off, 4));
                    }
                } else {
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        4,
                    );
                }
            }
            VmOp::LoadCapture8 {
                dst_off, cap_off, ..
            } => {
                if let Some(&(_, src_off, _)) =
                    cap_src.iter().find(|&&(c, _, w)| c == cap_off && w == 8)
                {
                    *op = VmOp::Copy8 { dst_off, src_off };
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        8,
                    );
                    if pure_copy_size(pure_copy_sizes, dst_off) == 8 && dst_off != src_off {
                        copy_src.push((dst_off, src_off, 8));
                    }
                } else {
                    invalidate_block_state(
                        &mut copy_src,
                        &mut imm32,
                        &mut imm64,
                        &mut cap_src,
                        dst_off,
                        8,
                    );
                }
            }
            VmOp::StoreCapture4 {
                cap_off,
                src_off,
                alive_bit,
            } => {
                let real_src = resolve_copy(&copy_src, src_off, 4);
                *op = VmOp::StoreCapture4 {
                    cap_off,
                    src_off: real_src,
                    alive_bit,
                };
                cap_src.clear();
                cap_src.push((cap_off, real_src, 4));
            }
            VmOp::StoreCapture8 {
                cap_off,
                src_off,
                alive_bit,
            } => {
                let real_src = resolve_copy(&copy_src, src_off, 8);
                *op = VmOp::StoreCapture8 {
                    cap_off,
                    src_off: real_src,
                    alive_bit,
                };
                cap_src.clear();
                cap_src.push((cap_off, real_src, 8));
            }
            VmOp::BorrowLocalFast { dst_off, .. }
            | VmOp::MoveVmRef { dst_off, .. }
            | VmOp::CloneVmRef { dst_off, .. }
            | VmOp::ProjectRefField { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    16,
                );
            }
            VmOp::CopyStrRef { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    24,
                );
            }
            VmOp::ReadTagSum { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::DerefFieldCopy4 { dst_off, .. }
            | VmOp::ReadTagRefSum { dst_off, .. }
            | VmOp::ReadTagRefU32 { dst_off, .. }
            | VmOp::ReadRefField4 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    4,
                );
            }
            VmOp::DerefFieldCopy8 { dst_off, .. } | VmOp::ReadRefField8 { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    8,
                );
            }
            VmOp::ConstructEnum1 {
                dst_off,
                src_off,
                variant_and_payoff,
                dst_drop_start,
                src_bit_and_size,
                dst_drop_len,
            } => {
                let src_bit = src_bit_and_size & 0x0FFF;
                let size_code = u32::from(src_bit_and_size >> 12);
                let new_src = if src_bit == 0x0FFF && matches!(size_code, 4 | 8) {
                    u16::try_from(resolve_copy(&copy_src, u32::from(src_off), size_code))
                        .unwrap_or(src_off)
                } else {
                    src_off
                };
                *op = VmOp::ConstructEnum1 {
                    dst_off,
                    src_off: new_src,
                    variant_and_payoff,
                    dst_drop_start,
                    src_bit_and_size,
                    dst_drop_len,
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::DropVmRef { .. } | VmOp::DropStrRef { .. } => {}
            VmOp::StrSliceLen { dst_off, .. } => {
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    USIZE_BYTES,
                );
            }
            VmOp::OptionUnwrapOr4 {
                dst_off,
                opt_off,
                def_off,
                item_off,
            } => {
                let new_def = u16::try_from(resolve_copy(&copy_src, u32::from(def_off), 4))
                    .unwrap_or(def_off);
                *op = VmOp::OptionUnwrapOr4 {
                    dst_off,
                    opt_off,
                    def_off: new_def,
                    item_off,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    4,
                );
            }
            VmOp::OptionUnwrapOr8 {
                dst_off,
                opt_off,
                def_off,
                item_off,
            } => {
                let new_def = u16::try_from(resolve_copy(&copy_src, u32::from(def_off), 8))
                    .unwrap_or(def_off);
                *op = VmOp::OptionUnwrapOr8 {
                    dst_off,
                    opt_off,
                    def_off: new_def,
                    item_off,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    8,
                );
            }
            VmOp::VecGet4 {
                dst_off,
                vec_off,
                idx_off,
                alive_bit,
            } => {
                let new_idx =
                    u16::try_from(resolve_copy(&copy_src, u32::from(idx_off), USIZE_BYTES))
                        .unwrap_or(idx_off);
                *op = VmOp::VecGet4 {
                    dst_off,
                    vec_off,
                    idx_off: new_idx,
                    alive_bit,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    4,
                );
            }
            VmOp::VecGet8 {
                dst_off,
                vec_off,
                idx_off,
                alive_bit,
            } => {
                let new_idx =
                    u16::try_from(resolve_copy(&copy_src, u32::from(idx_off), USIZE_BYTES))
                        .unwrap_or(idx_off);
                *op = VmOp::VecGet8 {
                    dst_off,
                    vec_off,
                    idx_off: new_idx,
                    alive_bit,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    u32::from(dst_off),
                    8,
                );
            }
            VmOp::StoreDerefFieldCopy4 {
                ref_off,
                src_off,
                field_off,
                alive_bit,
                place_idx,
            } => {
                let resolved = resolve_copy(&copy_src, u32::from(src_off), 4);
                let new_src = u16::try_from(resolved).unwrap_or(src_off);
                *op = VmOp::StoreDerefFieldCopy4 {
                    ref_off,
                    src_off: new_src,
                    field_off,
                    alive_bit,
                    place_idx,
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::StoreDerefFieldCopy8 {
                ref_off,
                src_off,
                field_off,
                alive_bit,
                place_idx,
            } => {
                let resolved = resolve_copy(&copy_src, u32::from(src_off), 8);
                let new_src = u16::try_from(resolved).unwrap_or(src_off);
                *op = VmOp::StoreDerefFieldCopy8 {
                    ref_off,
                    src_off: new_src,
                    field_off,
                    alive_bit,
                    place_idx,
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::AddI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                if let Some(val) = lookup_imm32(&imm32, right_off) {
                    let left = resolve_copy(&copy_src, left_off, 4);
                    *op = VmOp::AddI32Imm {
                        dst_off,
                        left_off: left,
                        imm: val as i32,
                    };
                } else if let Some(val) = lookup_imm32(&imm32, left_off) {
                    let right = resolve_copy(&copy_src, right_off, 4);
                    *op = VmOp::AddI32Imm {
                        dst_off,
                        left_off: right,
                        imm: val as i32,
                    };
                } else {
                    *op = VmOp::AddI32 {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, 4),
                        right_off: resolve_copy(&copy_src, right_off, 4),
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::SubI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                if let Some(val) = lookup_imm32(&imm32, right_off) {
                    let left = resolve_copy(&copy_src, left_off, 4);
                    *op = VmOp::SubI32Imm {
                        dst_off,
                        left_off: left,
                        imm: val as i32,
                    };
                } else {
                    *op = VmOp::SubI32 {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, 4),
                        right_off: resolve_copy(&copy_src, right_off, 4),
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::MulI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                if let Some(val) = lookup_imm32(&imm32, right_off) {
                    let left = resolve_copy(&copy_src, left_off, 4);
                    *op = VmOp::MulI32Imm {
                        dst_off,
                        left_off: left,
                        imm: val as i32,
                    };
                } else if let Some(val) = lookup_imm32(&imm32, left_off) {
                    let right = resolve_copy(&copy_src, right_off, 4);
                    *op = VmOp::MulI32Imm {
                        dst_off,
                        left_off: right,
                        imm: val as i32,
                    };
                } else {
                    *op = VmOp::MulI32 {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, 4),
                        right_off: resolve_copy(&copy_src, right_off, 4),
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::RemI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                if let Some(val) = lookup_imm32(&imm32, right_off)
                    && (val as i32) != 0
                {
                    let left = resolve_copy(&copy_src, left_off, 4);
                    *op = VmOp::RemI32Imm {
                        dst_off,
                        left_off: left,
                        imm: val as i32,
                    };
                } else {
                    *op = VmOp::RemI32 {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, 4),
                        right_off: resolve_copy(&copy_src, right_off, 4),
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::LtI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LtI32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::LeI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LeI32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::EqI32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::EqI32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::AddI32Imm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::AddI32Imm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::SubI32Imm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::SubI32Imm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::MulI32Imm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::MulI32Imm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::RemI32Imm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::RemI32Imm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::AddUsize {
                dst_off,
                left_off,
                right_off,
            } => {
                if let Some(imm) = lookup_usize_imm_u32(&imm32, &imm64, right_off) {
                    *op = VmOp::AddUsizeImm {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                        imm,
                    };
                } else if let Some(imm) = lookup_usize_imm_u32(&imm32, &imm64, left_off) {
                    *op = VmOp::AddUsizeImm {
                        dst_off,
                        left_off: resolve_copy(&copy_src, right_off, USIZE_BYTES),
                        imm,
                    };
                } else {
                    *op = VmOp::AddUsize {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                        right_off: resolve_copy(&copy_src, right_off, USIZE_BYTES),
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    USIZE_BYTES,
                );
            }
            VmOp::AddUsizeImm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::AddUsizeImm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    USIZE_BYTES,
                );
            }
            VmOp::RemUsizeImm {
                dst_off,
                left_off,
                imm,
            } => {
                *op = VmOp::RemUsizeImm {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                    imm,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    USIZE_BYTES,
                );
            }
            VmOp::LtUsize {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LtUsize {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                    right_off: resolve_copy(&copy_src, right_off, USIZE_BYTES),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::AddF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::AddF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
            }
            VmOp::SubF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::SubF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
            }
            VmOp::MulF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::MulF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
            }
            VmOp::DivF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::DivF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    8,
                );
            }
            VmOp::LtF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LtF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::LeF64 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LeF64 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 8),
                    right_off: resolve_copy(&copy_src, right_off, 8),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::AddF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::AddF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::SubF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::SubF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::MulF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::MulF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::DivF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::DivF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    4,
                );
            }
            VmOp::LtF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LtF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::LeF32 {
                dst_off,
                left_off,
                right_off,
            } => {
                *op = VmOp::LeF32 {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, 4),
                    right_off: resolve_copy(&copy_src, right_off, 4),
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    1,
                );
            }
            VmOp::IntBin {
                dst_off,
                left_off,
                right_off,
                op: bin_op,
                kind,
            } => {
                let sz = int_size(kind);
                if bin_op == BinaryOp::Remainder
                    && kind == IntegerType::Usize
                    && let Some(imm) = lookup_usize_imm_u32(&imm32, &imm64, right_off)
                    && imm != 0
                {
                    *op = VmOp::RemUsizeImm {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, USIZE_BYTES),
                        imm,
                    };
                } else {
                    *op = VmOp::IntBin {
                        dst_off,
                        left_off: resolve_copy(&copy_src, left_off, sz),
                        right_off: resolve_copy(&copy_src, right_off, sz),
                        op: bin_op,
                        kind,
                    };
                }
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    sz,
                );
            }
            VmOp::FloatBin {
                dst_off,
                left_off,
                right_off,
                op: bin_op,
                kind,
            } => {
                let sz = float_size(kind);
                *op = VmOp::FloatBin {
                    dst_off,
                    left_off: resolve_copy(&copy_src, left_off, sz),
                    right_off: resolve_copy(&copy_src, right_off, sz),
                    op: bin_op,
                    kind,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    sz,
                );
            }
            VmOp::NumUnary {
                dst_off,
                src_off,
                op: un_op,
                kind,
            } => {
                let sz = unary_kind_size(kind);
                *op = VmOp::NumUnary {
                    dst_off,
                    src_off: resolve_copy(&copy_src, src_off, sz),
                    op: un_op,
                    kind,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    sz,
                );
            }
            VmOp::IntCast {
                dst_off,
                src_off,
                from,
                target,
            } => {
                let from_sz = int_size(from);
                let target_sz = int_size(target);
                *op = VmOp::IntCast {
                    dst_off,
                    src_off: resolve_copy(&copy_src, src_off, from_sz),
                    from,
                    target,
                };
                invalidate_block_state(
                    &mut copy_src,
                    &mut imm32,
                    &mut imm64,
                    &mut cap_src,
                    dst_off,
                    target_sz,
                );
            }
            VmOp::CallDirect { call_idx } => {
                let args_idx = call_directs[call_idx as usize].args_idx as usize;
                for arg in arg_lists[args_idx].iter_mut() {
                    if arg.drop_bit_len == 0 {
                        let size = layouts.get(arg.layout_id).size;
                        arg.byte_offset = resolve_copy(&copy_src, arg.byte_offset, size);
                    }
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::CallDirectFast { call_idx } => {
                let call = fast_calls[call_idx as usize];
                let start = call.params_start as usize;
                let end = start + call.param_count as usize;
                for p in &mut fast_param_copies[start..end] {
                    if p.clear_src_bit == u16::MAX {
                        p.src_off = resolve_copy(&copy_src, p.src_off, u32::from(p.size));
                    }
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::CallValue { call_idx } => {
                let args_idx = call_values[call_idx as usize].args_idx as usize;
                for arg in arg_lists[args_idx].iter_mut() {
                    if arg.drop_bit_len == 0 {
                        let size = layouts.get(arg.layout_id).size;
                        arg.byte_offset = resolve_copy(&copy_src, arg.byte_offset, size);
                    }
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::Return { slot_idx } => {
                let slot = &mut return_slots[slot_idx as usize];
                if slot.drop_bit_len == 0 {
                    let size = layouts.get(slot.layout_id).size;
                    slot.byte_offset = resolve_copy(&copy_src, slot.byte_offset, size);
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::ReturnCopy4 { src_off } => {
                *op = VmOp::ReturnCopy4 {
                    src_off: resolve_copy(&copy_src, src_off, 4),
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::ReturnCopy8 { src_off } => {
                *op = VmOp::ReturnCopy8 {
                    src_off: resolve_copy(&copy_src, src_off, 8),
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::ReturnFastDrop4 { src_off } => {
                *op = VmOp::ReturnFastDrop4 {
                    src_off: resolve_copy(&copy_src, src_off, 4),
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::ReturnFastDrop8 { src_off } => {
                *op = VmOp::ReturnFastDrop8 {
                    src_off: resolve_copy(&copy_src, src_off, 8),
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::ReturnUnit | VmOp::ReturnFastDropUnit => {
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::SwitchTag {
                tag_off,
                table_idx,
                default,
            } => {
                *op = VmOp::SwitchTag {
                    tag_off: resolve_copy(&copy_src, tag_off, 4),
                    table_idx,
                    default,
                };
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::CallNativeRaw { call_idx } => {
                let call = raw_native_calls[call_idx as usize];
                for (i, arg) in arg_lists[call.args_idx as usize].iter_mut().enumerate() {
                    if (i == 0 && call.direct_arg0.is_some())
                        || (i == 1 && call.direct_arg1.is_some())
                    {
                        continue;
                    }
                    if arg.drop_bit_len == 0 {
                        let size = layouts.get(arg.layout_id).size;
                        arg.byte_offset = resolve_copy(&copy_src, arg.byte_offset, size);
                    }
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::Cold { idx } => {
                match cold_ops[idx as usize] {
                    ColdOp::TakePlace { place_idx, .. }
                    | ColdOp::BorrowPlace { place_idx, .. }
                    | ColdOp::StorePlace { place_idx, .. } => {
                        for step in &mut places[place_idx as usize].steps {
                            match step {
                                CompiledPlaceStep::ArrayIndex { index_off, .. }
                                | CompiledPlaceStep::SliceIndex { index_off, .. }
                                | CompiledPlaceStep::DynamicIndex { index_off } => {
                                    *index_off = resolve_copy(&copy_src, *index_off, USIZE_BYTES);
                                }
                                CompiledPlaceStep::DerefRef { .. }
                                | CompiledPlaceStep::Field { .. }
                                | CompiledPlaceStep::MapIndex { .. }
                                | CompiledPlaceStep::DynamicField { .. } => {}
                            }
                        }
                    }
                    ColdOp::ConstructStruct { args_idx, .. }
                    | ColdOp::ConstructEnum { args_idx, .. }
                    | ColdOp::BuildTuple { args_idx, .. }
                    | ColdOp::BuildArray { args_idx, .. } => {
                        for arg in arg_lists[args_idx as usize].iter_mut() {
                            if arg.drop_bit_len == 0 {
                                let size = layouts.get(arg.layout_id).size;
                                arg.byte_offset = resolve_copy(&copy_src, arg.byte_offset, size);
                            }
                        }
                    }
                    _ => {}
                }
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
            VmOp::DropLocal { .. }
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
            | VmOp::IteratorNext { .. }
            | VmOp::MatchFail => {
                copy_src.clear();
                imm32.clear();
                imm64.clear();
                cap_src.clear();
            }
        }
    }
}
