//! Zero-`Value` linear-stack virtual machine executing compact 16-byte `VmOp` streams over `VmStack`.

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use super::*;
use crate::image::{
    borrow::{self, ModuleSlots},
    instance::LinkedBytecodeInner,
    raw_ops,
    vm_op::{SlotRef, SwitchTable, VmOp},
    vm_stack::{StackMark, VmStack},
};

mod ops_aggregates;
pub(super) mod ops_bridge;
mod ops_calls;
mod ops_cold;
mod ops_memory;
mod ops_numeric;
mod ops_places;
mod ops_places_map;
mod ops_reentrant;
pub(super) mod setup;

pub(in crate::image) struct CallFrame {
    pub(super) function: u32,
    pub(super) pc: u32,
    pub(super) base: NonNull<u8>,
    pub(super) mark: StackMark,
    pub(super) depth: u16,
    pub(super) return_action: ReturnAction,
}

#[derive(Clone, Copy)]
pub(super) enum ReturnAction {
    Complete,
    CopySlot {
        dst_off: u32,
        size: u16,
    },
    Register(SlotRef),
    RawSlot {
        dst_ptr: *mut u8,
    },
    IntoIterator {
        dst: SlotRef,
    },
    IteratorNext {
        dst: SlotRef,
        some_target: u32,
        none_target: u32,
    },
}

pub(super) enum ReturnOutcome {
    Continue,
    Value(Value),
    RawDone,
}

pub(in crate::image) struct VmState {
    pub(in crate::image) stack: VmStack,
    pub(in crate::image) frames: Vec<CallFrame>,
    pub(in crate::image) module_slots: Option<ModuleSlots>,
    pub(in crate::image) steps: usize,
    pub(in crate::image) max_steps: usize,
    pub(in crate::image) max_call_depth: usize,
    pub(in crate::image) root_is_module_entry: bool,
}

pub(in crate::image) struct VirtualMachine<'a> {
    pub(super) linked: &'a Rc<LinkedBytecodeInner>,
    pub(super) state: &'a mut VmState,
}

#[cold]
fn step_limit_error(max_steps: usize, span: Span) -> BytecodeError {
    BytecodeError::new(
        format!("bytecode execution exceeded the {max_steps} step limit"),
        span,
    )
}

#[cold]
fn int_overflow_error(span: Span) -> BytecodeError {
    BytecodeError::new("integer overflow", span)
}

#[cold]
fn div_by_zero_error(span: Span) -> BytecodeError {
    BytecodeError::new("division by zero", span)
}

#[cold]
fn moved_local_error(span: Span) -> BytecodeError {
    BytecodeError::new("use of moved or uninitialized local", span)
}

#[cold]
fn immutable_local_error(span: Span) -> BytecodeError {
    BytecodeError::new("cannot assign to immutable local", span)
}

#[cold]
fn referenced_replace_error(span: Span) -> BytecodeError {
    BytecodeError::new(
        "cannot replace a value while part of it is referenced",
        span,
    )
}

macro_rules! charge_block_steps {
    ($self:expr, $steps_table:expr, $spans:expr, $pc:expr) => {{
        // SAFETY: all control-flow targets and fallthroughs are validated `< ops.len()` at link time.
        let count = unsafe { *$steps_table.get_unchecked($pc) } as usize;
        let next_steps = $self.state.steps + count;
        if next_steps > $self.state.max_steps {
            return Err(step_limit_error($self.state.max_steps, $spans[$pc]));
        }
        $self.state.steps = next_steps;
    }};
}

impl VirtualMachine<'_> {
    #[inline(always)]
    pub(super) fn layouts(&self) -> &LayoutTable {
        &self.linked.layout_table
    }

    #[inline(always)]
    pub(super) fn frame(&self) -> &CallFrame {
        self.state
            .frames
            .last()
            .expect("VM always has an active frame")
    }

    #[inline(always)]
    pub(super) fn frame_mut(&mut self) -> &mut CallFrame {
        self.state
            .frames
            .last_mut()
            .expect("VM always has an active frame")
    }

    /// Executes the active frames until the call depth returns to `base_depth`,
    /// automatically unwinding any frames pushed above `base_depth` on error.
    pub(super) fn run_until_depth(&mut self, base_depth: usize) -> Result<Value, BytecodeError> {
        let result = self.run_loop(base_depth);
        match result {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(BytecodeError::new(
                "internal VM error: expected Value return from run_until_depth",
                Span::default(),
            )),
            Err(err) => {
                self.unwind_to(base_depth);
                Err(err)
            }
        }
    }

    /// Executes the active frames until a `ReturnAction::RawSlot` returns to `base_depth`,
    /// writing the return bytes directly into the caller's target pointer with zero `Value` boxing.
    pub(super) fn run_until_depth_raw(&mut self, base_depth: usize) -> Result<(), BytecodeError> {
        let result = self.run_loop(base_depth);
        match result {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(BytecodeError::new(
                "internal VM error: expected RawSlot return from run_until_depth_raw",
                Span::default(),
            )),
            Err(err) => {
                self.unwind_to(base_depth);
                Err(err)
            }
        }
    }

    fn run_loop(&mut self, base_depth: usize) -> Result<Option<Value>, BytecodeError> {
        let linked = Rc::clone(self.linked);
        loop {
            debug_assert!(self.state.frames.len() > base_depth);
            let mut frame_idx = self.state.frames.len() - 1;
            let fn_idx = self.state.frames[frame_idx].function as usize;
            let mut base = self.state.frames[frame_idx].base.as_ptr();
            let mut pc = self.state.frames[frame_idx].pc as usize;
            let mut compiled = &linked.compiled_functions[fn_idx];
            let mut plan = &linked.frame_plans[fn_idx];
            let mut ops = compiled.ops.as_ref();
            let mut spans = compiled.spans.as_ref();
            let mut steps_table = compiled.straight_line_steps.as_ref();

            if pc >= ops.len() {
                let func = &linked.module.functions[fn_idx];
                return Err(BytecodeError::new(
                    format!("instruction pointer is out of bounds in `{}`", func.name),
                    func.span,
                ));
            }
            charge_block_steps!(self, steps_table, spans, pc);

            // Tight intra-frame hot dispatch loop: 16B VmOps, link-time validated PCs,
            // and basic-block step accounting with zero per-op step or bounds checks.
            loop {
                // SAFETY: link-time validation guarantees all targets < ops.len() and
                // that the final op is an unconditional terminator.
                let op = unsafe { *ops.get_unchecked(pc) };
                let op_pc = pc;
                pc += 1;

                match op {
                    VmOp::Nop => {}
                    VmOp::LoadImm8 { dst_off, val } => unsafe {
                        *base.add(dst_off as usize) = val;
                    },
                    VmOp::LoadImm16 { dst_off, val } => unsafe {
                        ptr::write(base.add(dst_off as usize).cast::<u16>(), val);
                    },
                    VmOp::LoadImm32 { dst_off, val } => unsafe {
                        ptr::write(base.add(dst_off as usize).cast::<u32>(), val);
                    },
                    VmOp::LoadImm64 { dst_off, val } => unsafe {
                        ptr::write(base.add(dst_off as usize).cast::<u64>(), val);
                    },
                    VmOp::LoadImm128 { dst_off, idx } => unsafe {
                        ptr::write(
                            base.add(dst_off as usize).cast::<i128>(),
                            compiled.i128_consts[idx as usize],
                        );
                    },
                    VmOp::Copy4 { dst_off, src_off } => unsafe {
                        let v = ptr::read(base.add(src_off as usize).cast::<u32>());
                        ptr::write(base.add(dst_off as usize).cast::<u32>(), v);
                    },
                    VmOp::Copy8 { dst_off, src_off } => unsafe {
                        let v = ptr::read(base.add(src_off as usize).cast::<u64>());
                        ptr::write(base.add(dst_off as usize).cast::<u64>(), v);
                    },
                    VmOp::CopyBitwise {
                        dst_off,
                        src_off,
                        size,
                    } => unsafe {
                        ptr::copy_nonoverlapping(
                            base.add(src_off as usize),
                            base.add(dst_off as usize),
                            size as usize,
                        );
                    },
                    VmOp::LoadFieldChecked4 {
                        dst_off,
                        src_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let v = ptr::read(base.add(src_off as usize).cast::<u32>());
                        ptr::write(base.add(dst_off as usize).cast::<u32>(), v);
                    },
                    VmOp::LoadFieldChecked8 {
                        dst_off,
                        src_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let v = ptr::read(base.add(src_off as usize).cast::<u64>());
                        ptr::write(base.add(dst_off as usize).cast::<u64>(), v);
                    },
                    VmOp::LoadCapture4 {
                        dst_off,
                        cap_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let cell: &borrow::CaptureCell =
                            &*base.add(cap_off as usize).cast::<Rc<borrow::CaptureCell>>();
                        if !cell.initialized.get() {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let v = ptr::read(cell.inline_data_ptr().cast::<u32>());
                        ptr::write(base.add(dst_off as usize).cast::<u32>(), v);
                    },
                    VmOp::LoadCapture8 {
                        dst_off,
                        cap_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let cell: &borrow::CaptureCell =
                            &*base.add(cap_off as usize).cast::<Rc<borrow::CaptureCell>>();
                        if !cell.initialized.get() {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let v = ptr::read(cell.inline_data_ptr().cast::<u64>());
                        ptr::write(base.add(dst_off as usize).cast::<u64>(), v);
                    },
                    VmOp::StoreCapture4 {
                        cap_off,
                        src_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let cell: &borrow::CaptureCell =
                            &*base.add(cap_off as usize).cast::<Rc<borrow::CaptureCell>>();
                        if !cell.mutable {
                            return Err(immutable_local_error(spans[op_pc]));
                        }
                        if !borrow::BorrowHeader::can_overwrite(cell.inline_header_ptr()) {
                            return Err(referenced_replace_error(spans[op_pc]));
                        }
                        let v = ptr::read(base.add(src_off as usize).cast::<u32>());
                        ptr::write(cell.inline_data_ptr().cast::<u32>(), v);
                        cell.initialized.set(true);
                    },
                    VmOp::StoreCapture8 {
                        cap_off,
                        src_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit as u16) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let cell: &borrow::CaptureCell =
                            &*base.add(cap_off as usize).cast::<Rc<borrow::CaptureCell>>();
                        if !cell.mutable {
                            return Err(immutable_local_error(spans[op_pc]));
                        }
                        if !borrow::BorrowHeader::can_overwrite(cell.inline_header_ptr()) {
                            return Err(referenced_replace_error(spans[op_pc]));
                        }
                        let v = ptr::read(base.add(src_off as usize).cast::<u64>());
                        ptr::write(cell.inline_data_ptr().cast::<u64>(), v);
                        cell.initialized.set(true);
                    },
                    VmOp::BorrowLocalFast {
                        dst_off,
                        src_off,
                        hdr_idx,
                        dst_bit_mut,
                        local_bit,
                    } => unsafe {
                        if local_bit != u16::MAX && !raw_ops::bit_get(base.cast::<u64>(), local_bit)
                        {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let hdr = base
                            .add(plan.borrow_headers_offset as usize)
                            .cast::<borrow::BorrowHeader>()
                            .add(usize::from(hdr_idx));
                        let mutable = (dst_bit_mut & 0x8000) != 0;
                        let dst_bit = dst_bit_mut & 0x7FFF;
                        let vm_ref = borrow::VmRef::new_stack(
                            NonNull::new_unchecked(base.add(usize::from(src_off))),
                            hdr,
                            mutable,
                        )
                        .map_err(|msg| BytecodeError::new(msg, spans[op_pc]))?;
                        ptr::write(
                            base.add(usize::from(dst_off)).cast::<borrow::VmRef>(),
                            vm_ref,
                        );
                        raw_ops::bit_set(base.cast::<u64>(), dst_bit);
                    },
                    VmOp::DerefFieldCopy4 {
                        dst_off,
                        ref_off,
                        field_off,
                        alive_bit,
                        place_idx,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let v = ptr::read(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(field_off))
                                    .cast::<u32>(),
                            );
                            ptr::write(base.add(usize::from(dst_off)).cast::<u32>(), v);
                        } else {
                            self.exec_deref_field_fallback(
                                base,
                                plan,
                                &compiled.places,
                                dst_off,
                                ref_off,
                                place_idx,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::DerefFieldCopy8 {
                        dst_off,
                        ref_off,
                        field_off,
                        alive_bit,
                        place_idx,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let v = ptr::read(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(field_off))
                                    .cast::<u64>(),
                            );
                            ptr::write(base.add(usize::from(dst_off)).cast::<u64>(), v);
                        } else {
                            self.exec_deref_field_fallback(
                                base,
                                plan,
                                &compiled.places,
                                dst_off,
                                ref_off,
                                place_idx,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::StoreDerefFieldCopy4 {
                        ref_off,
                        src_off,
                        field_off,
                        alive_bit,
                        place_idx,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.is_mutable()
                            && vm_ref
                                .stack_header()
                                .is_some_and(|h| (*h).child_count() == 0)
                        {
                            let v = ptr::read(base.add(usize::from(src_off)).cast::<u32>());
                            ptr::write(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(field_off))
                                    .cast::<u32>(),
                                v,
                            );
                        } else {
                            self.exec_store_deref_field_fallback(
                                base,
                                plan,
                                &compiled.places,
                                src_off,
                                place_idx,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::StoreDerefFieldCopy8 {
                        ref_off,
                        src_off,
                        field_off,
                        alive_bit,
                        place_idx,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.is_mutable()
                            && vm_ref
                                .stack_header()
                                .is_some_and(|h| (*h).child_count() == 0)
                        {
                            let v = ptr::read(base.add(usize::from(src_off)).cast::<u64>());
                            ptr::write(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(field_off))
                                    .cast::<u64>(),
                                v,
                            );
                        } else {
                            self.exec_store_deref_field_fallback(
                                base,
                                plan,
                                &compiled.places,
                                src_off,
                                place_idx,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::DropVmRef { ref_off, drop_bit } => unsafe {
                        let flags = base.cast::<u64>();
                        if raw_ops::bit_get(flags, drop_bit as u16) {
                            raw_ops::bit_clear(flags, drop_bit as u16);
                            (*base.add(ref_off as usize).cast::<borrow::VmRef>()).drop_ref();
                        }
                    },
                    VmOp::MoveVmRef {
                        dst_off,
                        src_off,
                        dst_bit,
                        src_bit,
                    } => unsafe {
                        let flags = base.cast::<u64>();
                        if !raw_ops::bit_get(flags, src_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        raw_ops::bit_clear(flags, src_bit);
                        let moved =
                            ptr::read(base.add(usize::from(src_off)).cast::<borrow::VmRef>());
                        if raw_ops::bit_get(flags, dst_bit) {
                            (*base.add(usize::from(dst_off)).cast::<borrow::VmRef>()).drop_ref();
                        }
                        ptr::write(
                            base.add(usize::from(dst_off)).cast::<borrow::VmRef>(),
                            moved,
                        );
                        raw_ops::bit_set(flags, dst_bit);
                    },
                    VmOp::CloneVmRef {
                        dst_off,
                        src_off,
                        dst_bit,
                        src_bit,
                    } => unsafe {
                        let flags = base.cast::<u64>();
                        if !raw_ops::bit_get(flags, src_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let cloned = (*base.add(usize::from(src_off)).cast::<borrow::VmRef>())
                            .clone_ref()
                            .map_err(|msg| BytecodeError::new(msg, spans[op_pc]))?;
                        ptr::write(
                            base.add(usize::from(dst_off)).cast::<borrow::VmRef>(),
                            cloned,
                        );
                        raw_ops::bit_set(flags, dst_bit);
                    },
                    VmOp::DropStrRef { ref_off, drop_bit } => unsafe {
                        let flags = base.cast::<u64>();
                        if raw_ops::bit_get(flags, drop_bit as u16) {
                            raw_ops::bit_clear(flags, drop_bit as u16);
                            (*base.add(ref_off as usize).cast::<borrow::VmStrRef>()).drop_ref();
                        }
                    },
                    VmOp::CopyStrRef {
                        dst_off,
                        src_off,
                        dst_bit_clone,
                        src_bit,
                    } => unsafe {
                        Self::exec_copy_str_ref(
                            base,
                            dst_off,
                            src_off,
                            dst_bit_clone,
                            src_bit,
                            spans[op_pc],
                        )?;
                    },
                    VmOp::ReadTagSum {
                        dst_off,
                        src_off,
                        tags,
                    } => unsafe {
                        let is_result = (tags & 0x8000) != 0;
                        let true_tag = tags >> 16;
                        let false_tag = tags & 0x7FFF;
                        let ptr = base.add(src_off as usize);
                        let is_true = if is_result {
                            ptr::read(ptr.cast::<u32>()) == 0
                        } else {
                            *ptr == 1
                        };
                        ptr::write(
                            base.add(dst_off as usize).cast::<u32>(),
                            if is_true { true_tag } else { false_tag },
                        );
                    },
                    VmOp::ReadTagRefSum {
                        dst_off,
                        ref_off,
                        tags,
                        cold_idx,
                    } => unsafe {
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let is_result = (tags & 0x8000) != 0;
                            let true_tag = tags >> 16;
                            let false_tag = tags & 0x7FFF;
                            let ptr = vm_ref.target.as_ptr() as *const u8;
                            let is_true = if is_result {
                                ptr::read(ptr.cast::<u32>()) == 0
                            } else {
                                *ptr == 1
                            };
                            ptr::write(
                                base.add(usize::from(dst_off)).cast::<u32>(),
                                if is_true { true_tag } else { false_tag },
                            );
                        } else {
                            let cold = compiled.cold_ops.get_unchecked(usize::from(cold_idx));
                            self.exec_cold_op(
                                frame_idx,
                                base,
                                plan,
                                compiled,
                                cold,
                                pc,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::ReadTagRefU32 {
                        dst_off,
                        ref_off,
                        cold_idx,
                    } => unsafe {
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let tag = ptr::read(vm_ref.target.as_ptr().cast::<u32>());
                            ptr::write(base.add(usize::from(dst_off)).cast::<u32>(), tag);
                        } else {
                            let cold = compiled.cold_ops.get_unchecked(usize::from(cold_idx));
                            self.exec_cold_op(
                                frame_idx,
                                base,
                                plan,
                                compiled,
                                cold,
                                pc,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::ProjectRefField {
                        dst_off,
                        src_off,
                        byte_off,
                        hdr_delta_mut,
                        dst_bit,
                        cold_idx,
                    } => unsafe {
                        let vm_ref = *base.add(usize::from(src_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let mutable = (hdr_delta_mut & 0x8000) != 0;
                            let hdr_delta = hdr_delta_mut & 0x7FFF;
                            let child_ref = vm_ref
                                .project_direct(u32::from(byte_off), hdr_delta, mutable)
                                .map_err(|msg| BytecodeError::new(msg, spans[op_pc]))?;
                            ptr::write(
                                base.add(usize::from(dst_off)).cast::<borrow::VmRef>(),
                                child_ref,
                            );
                            raw_ops::bit_set(base.cast::<u64>(), dst_bit);
                        } else {
                            let cold = compiled.cold_ops.get_unchecked(usize::from(cold_idx));
                            self.exec_cold_op(
                                frame_idx,
                                base,
                                plan,
                                compiled,
                                cold,
                                pc,
                                spans[op_pc],
                            )?;
                        }
                    },
                    VmOp::ReadRefField4 {
                        dst_off,
                        ref_off,
                        byte_off,
                        cold_idx,
                    } => unsafe {
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let v = ptr::read(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(byte_off))
                                    .cast::<u32>(),
                            );
                            ptr::write(base.add(usize::from(dst_off)).cast::<u32>(), v);
                        } else {
                            let cold = compiled.cold_ops.get_unchecked(usize::from(cold_idx));
                            self.exec_read_ref_field_dynamic(base, dst_off, cold, spans[op_pc])?;
                        }
                    },
                    VmOp::ReadRefField8 {
                        dst_off,
                        ref_off,
                        byte_off,
                        cold_idx,
                    } => unsafe {
                        let vm_ref = *base.add(usize::from(ref_off)).cast::<borrow::VmRef>();
                        if vm_ref.dynamic_guard().is_none() {
                            let v = ptr::read(
                                vm_ref
                                    .target
                                    .as_ptr()
                                    .add(usize::from(byte_off))
                                    .cast::<u64>(),
                            );
                            ptr::write(base.add(usize::from(dst_off)).cast::<u64>(), v);
                        } else {
                            let cold = compiled.cold_ops.get_unchecked(usize::from(cold_idx));
                            self.exec_read_ref_field_dynamic(base, dst_off, cold, spans[op_pc])?;
                        }
                    },
                    VmOp::ConstructEnum1 {
                        dst_off,
                        src_off,
                        variant_and_payoff,
                        dst_drop_start,
                        src_bit_and_size,
                        dst_drop_len,
                    } => unsafe {
                        let dst_base = base.add(usize::from(dst_off));
                        let variant = u32::from(variant_and_payoff & 0xFF);
                        let payload_off = usize::from(variant_and_payoff >> 8);
                        ptr::write(dst_base.cast::<u32>(), variant);
                        let src_bit = src_bit_and_size & 0x0FFF;
                        let size_code = src_bit_and_size >> 12;
                        let flags = base.cast::<u64>();
                        if src_bit != 0x0FFF {
                            raw_ops::bit_clear(flags, src_bit);
                        }
                        match size_code {
                            4 => {
                                let v = ptr::read(base.add(usize::from(src_off)).cast::<u32>());
                                ptr::write(dst_base.add(payload_off).cast::<u32>(), v);
                            }
                            8 => {
                                let v = ptr::read(base.add(usize::from(src_off)).cast::<u64>());
                                ptr::write(dst_base.add(payload_off).cast::<u64>(), v);
                            }
                            _ => {}
                        }
                        if dst_drop_len > 0 {
                            raw_ops::bits_set_range(flags, dst_drop_start, dst_drop_len);
                        }
                    },
                    VmOp::StrSliceLen {
                        dst_off,
                        src_off,
                        src_bit,
                    } => unsafe {
                        let flags = base.cast::<u64>();
                        if src_bit != u32::MAX && (src_bit & 0x8000_0000) != 0 {
                            if !raw_ops::bit_get(flags, (src_bit & 0x7FFF_FFFF) as u16) {
                                return Err(moved_local_error(spans[op_pc]));
                            }
                            let len = (*base.add(src_off as usize).cast::<borrow::VmStrRef>()).len;
                            ptr::write(base.add(dst_off as usize).cast::<usize>(), len);
                        } else {
                            let str_ref =
                                ptr::read(base.add(src_off as usize).cast::<borrow::VmStrRef>());
                            let len = str_ref.len;
                            if src_bit != u32::MAX && raw_ops::bit_get(flags, src_bit as u16) {
                                raw_ops::bit_clear(flags, src_bit as u16);
                                str_ref.drop_ref();
                            }
                            ptr::write(base.add(dst_off as usize).cast::<usize>(), len);
                        }
                    },
                    VmOp::OptionUnwrapOr4 {
                        dst_off,
                        opt_off,
                        def_off,
                        item_off,
                    } => unsafe {
                        let v = if *base.add(usize::from(opt_off)) == 1 {
                            ptr::read(
                                base.add(usize::from(opt_off) + usize::from(item_off))
                                    .cast::<u32>(),
                            )
                        } else {
                            ptr::read(base.add(usize::from(def_off)).cast::<u32>())
                        };
                        ptr::write(base.add(usize::from(dst_off)).cast::<u32>(), v);
                    },
                    VmOp::OptionUnwrapOr8 {
                        dst_off,
                        opt_off,
                        def_off,
                        item_off,
                    } => unsafe {
                        let v = if *base.add(usize::from(opt_off)) == 1 {
                            ptr::read(
                                base.add(usize::from(opt_off) + usize::from(item_off))
                                    .cast::<u64>(),
                            )
                        } else {
                            ptr::read(base.add(usize::from(def_off)).cast::<u64>())
                        };
                        ptr::write(base.add(usize::from(dst_off)).cast::<u64>(), v);
                    },
                    VmOp::VecGet4 {
                        dst_off,
                        vec_off,
                        idx_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let index = ptr::read(base.add(usize::from(idx_off)).cast::<usize>());
                        let col = &*base
                            .add(usize::from(vec_off))
                            .cast::<super::containers::VmCollection>();
                        let super::containers::RawCollectionData::Vec(buf) =
                            &*col.cell().data.get()
                        else {
                            unreachable!()
                        };
                        if index >= buf.len() {
                            return Err(BytecodeError::new(
                                format!("sequence index {index} is out of bounds"),
                                spans[op_pc],
                            ));
                        }
                        let v = ptr::read(buf.elem_ptr(index).cast::<u32>());
                        ptr::write(base.add(usize::from(dst_off)).cast::<u32>(), v);
                    },
                    VmOp::VecGet8 {
                        dst_off,
                        vec_off,
                        idx_off,
                        alive_bit,
                    } => unsafe {
                        if !raw_ops::bit_get(base.cast::<u64>(), alive_bit) {
                            return Err(moved_local_error(spans[op_pc]));
                        }
                        let index = ptr::read(base.add(usize::from(idx_off)).cast::<usize>());
                        let col = &*base
                            .add(usize::from(vec_off))
                            .cast::<super::containers::VmCollection>();
                        let super::containers::RawCollectionData::Vec(buf) =
                            &*col.cell().data.get()
                        else {
                            unreachable!()
                        };
                        if index >= buf.len() {
                            return Err(BytecodeError::new(
                                format!("sequence index {index} is out of bounds"),
                                spans[op_pc],
                            ));
                        }
                        let v = ptr::read(buf.elem_ptr(index).cast::<u64>());
                        ptr::write(base.add(usize::from(dst_off)).cast::<u64>(), v);
                    },
                    VmOp::DropLocal { local } => {
                        self.exec_drop_local(base, plan, local);
                    }
                    VmOp::AddI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        let Some(res) = a.checked_add(b) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::SubI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        let Some(res) = a.checked_sub(b) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::MulI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        let Some(res) = a.checked_mul(b) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::RemI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        if b == 0 {
                            return Err(div_by_zero_error(spans[op_pc]));
                        }
                        let Some(res) = a.checked_rem(b) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::LtI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        *base.add(dst_off as usize) = u8::from(a < b);
                    },
                    VmOp::LeI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        *base.add(dst_off as usize) = u8::from(a <= b);
                    },
                    VmOp::EqI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        *base.add(dst_off as usize) = u8::from(a == b);
                    },
                    VmOp::AddI32Imm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let Some(res) = a.checked_add(imm) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::SubI32Imm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let Some(res) = a.checked_sub(imm) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::MulI32Imm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let Some(res) = a.checked_mul(imm) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::RemI32Imm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let Some(res) = a.checked_rem(imm) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<i32>(), res);
                    },
                    VmOp::AddUsize {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<usize>());
                        let b = ptr::read(base.add(right_off as usize).cast::<usize>());
                        let Some(res) = a.checked_add(b) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<usize>(), res);
                    },
                    VmOp::AddUsizeImm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<usize>());
                        let Some(res) = a.checked_add(imm as usize) else {
                            return Err(int_overflow_error(spans[op_pc]));
                        };
                        ptr::write(base.add(dst_off as usize).cast::<usize>(), res);
                    },
                    VmOp::RemUsizeImm {
                        dst_off,
                        left_off,
                        imm,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<usize>());
                        ptr::write(
                            base.add(dst_off as usize).cast::<usize>(),
                            a % (imm as usize),
                        );
                    },
                    VmOp::LtUsize {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<usize>());
                        let b = ptr::read(base.add(right_off as usize).cast::<usize>());
                        *base.add(dst_off as usize) = u8::from(a < b);
                    },
                    VmOp::AddF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        ptr::write(base.add(dst_off as usize).cast::<f64>(), a + b);
                    },
                    VmOp::SubF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        ptr::write(base.add(dst_off as usize).cast::<f64>(), a - b);
                    },
                    VmOp::MulF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        ptr::write(base.add(dst_off as usize).cast::<f64>(), a * b);
                    },
                    VmOp::DivF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        if b == 0.0 {
                            return Err(div_by_zero_error(spans[op_pc]));
                        }
                        ptr::write(base.add(dst_off as usize).cast::<f64>(), a / b);
                    },
                    VmOp::LtF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        *base.add(dst_off as usize) = u8::from(a < b);
                    },
                    VmOp::LeF64 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f64>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f64>());
                        *base.add(dst_off as usize) = u8::from(a <= b);
                    },
                    VmOp::AddF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        ptr::write(base.add(dst_off as usize).cast::<f32>(), a + b);
                    },
                    VmOp::SubF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        ptr::write(base.add(dst_off as usize).cast::<f32>(), a - b);
                    },
                    VmOp::MulF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        ptr::write(base.add(dst_off as usize).cast::<f32>(), a * b);
                    },
                    VmOp::DivF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        if b == 0.0 {
                            return Err(div_by_zero_error(spans[op_pc]));
                        }
                        ptr::write(base.add(dst_off as usize).cast::<f32>(), a / b);
                    },
                    VmOp::LtF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        *base.add(dst_off as usize) = u8::from(a < b);
                    },
                    VmOp::LeF32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<f32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<f32>());
                        *base.add(dst_off as usize) = u8::from(a <= b);
                    },
                    VmOp::IntBin {
                        dst_off,
                        left_off,
                        right_off,
                        op,
                        kind,
                    } => unsafe {
                        ops_numeric::exec_int_bin(
                            base,
                            dst_off,
                            left_off,
                            right_off,
                            op,
                            kind,
                            spans[op_pc],
                        )?;
                    },
                    VmOp::FloatBin {
                        dst_off,
                        left_off,
                        right_off,
                        op,
                        kind,
                    } => unsafe {
                        ops_numeric::exec_float_bin(
                            base,
                            dst_off,
                            left_off,
                            right_off,
                            op,
                            kind,
                            spans[op_pc],
                        )?;
                    },
                    VmOp::NumUnary {
                        dst_off,
                        src_off,
                        op,
                        kind,
                    } => unsafe {
                        ops_numeric::exec_num_unary(
                            base,
                            dst_off,
                            src_off,
                            op,
                            kind,
                            spans[op_pc],
                        )?;
                    },
                    VmOp::IntCast {
                        dst_off,
                        src_off,
                        from,
                        target,
                    } => unsafe {
                        ops_numeric::exec_int_cast(
                            base,
                            dst_off,
                            src_off,
                            from,
                            target,
                            spans[op_pc],
                        )?;
                    },
                    VmOp::Jump { target } => {
                        pc = target as usize;
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::Branch {
                        cond_off,
                        then_target,
                        else_target,
                    } => {
                        let cond = unsafe { *base.add(cond_off as usize).cast::<bool>() };
                        pc = if cond {
                            then_target as usize
                        } else {
                            else_target as usize
                        };
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchIfFalse {
                        cond_off,
                        false_target,
                    } => {
                        if !unsafe { *base.add(cond_off as usize).cast::<bool>() } {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLtI32 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<i32>()) };
                        if a >= b {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLtI32Imm {
                        left_off,
                        imm,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        if a >= imm {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLeI32 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<i32>()) };
                        if a > b {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLeI32Imm {
                        left_off,
                        imm,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        if a > imm {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchEqI32 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<i32>()) };
                        if a != b {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchEqI32Imm {
                        left_off,
                        imm,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        if a != imm {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchNeI32 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<i32>()) };
                        if a == b {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchNeI32Imm {
                        left_off,
                        imm,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<i32>()) };
                        if a == imm {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLtUsize {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<usize>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<usize>()) };
                        if a >= b {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLtF64 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<f64>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<f64>()) };
                        if a < b {
                            // fall through
                        } else {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::BranchLtF32 {
                        left_off,
                        right_off,
                        false_target,
                    } => {
                        let a = unsafe { ptr::read(base.add(left_off as usize).cast::<f32>()) };
                        let b = unsafe { ptr::read(base.add(right_off as usize).cast::<f32>()) };
                        if a < b {
                            // fall through
                        } else {
                            pc = false_target as usize;
                        }
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::SwitchTag {
                        tag_off,
                        table_idx,
                        default,
                    } => {
                        let disc = unsafe { ptr::read(base.add(tag_off as usize).cast::<u32>()) };
                        pc = match &compiled.switch_tables[table_idx as usize] {
                            SwitchTable::Dense(targets) => {
                                targets.get(disc as usize).copied().unwrap_or(default)
                            }
                            SwitchTable::Sparse(pairs) => pairs
                                .iter()
                                .find_map(|&(case, target)| (case == disc).then_some(target))
                                .unwrap_or(default),
                        } as usize;
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::IteratorNext {
                        data_idx,
                        some_target,
                        none_target,
                    } => {
                        let data = unsafe { *compiled.iter_nexts.get_unchecked(data_idx as usize) };
                        self.state.frames[frame_idx].pc = pc as u32;
                        let depth_before = self.state.frames.len();
                        self.exec_iterator_next(
                            base,
                            data,
                            some_target,
                            none_target,
                            spans[op_pc],
                        )?;
                        if self.state.frames.len() != depth_before {
                            break;
                        }
                        pc = self.state.frames[frame_idx].pc as usize;
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::CallDirect { call_idx } => {
                        let call = compiled.call_directs[call_idx as usize];
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_direct(
                            base,
                            call.dst,
                            call.function,
                            &compiled.arg_lists[call.args_idx as usize],
                            spans[op_pc],
                        )?;
                        break;
                    }
                    VmOp::CallDirectFast { call_idx } => {
                        // SAFETY: `call_idx` is validated `< fast_calls.len()` at link time.
                        let call = unsafe { *compiled.fast_calls.get_unchecked(call_idx as usize) };
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.ensure_call_capacity(spans[op_pc])?;
                        let callee_fn_idx = call.function as usize;
                        let callee_plan = &linked.frame_plans[callee_fn_idx];
                        let depth = (self.state.frames.len() + 1) as u16;
                        let (callee_base, mark) = self
                            .state
                            .stack
                            .alloc_frame(callee_plan.total_bytes, spans[op_pc])?;
                        let callee_raw = callee_base.as_ptr();
                        if callee_plan.drop_flag_words == 1 {
                            unsafe {
                                ptr::write(
                                    callee_raw.cast::<u64>(),
                                    callee_plan.fast_entry_drop_mask,
                                );
                            }
                        }
                        let start = call.params_start as usize;
                        let end = start + call.param_count as usize;
                        for &p in &compiled.fast_param_copies[start..end] {
                            unsafe {
                                if p.clear_src_bit != u16::MAX {
                                    raw_ops::bit_clear(base.cast::<u64>(), p.clear_src_bit);
                                }
                                match p.size {
                                    4 => {
                                        let v =
                                            ptr::read(base.add(p.src_off as usize).cast::<u32>());
                                        ptr::write(
                                            callee_raw.add(p.dst_off as usize).cast::<u32>(),
                                            v,
                                        );
                                    }
                                    8 => {
                                        let v =
                                            ptr::read(base.add(p.src_off as usize).cast::<u64>());
                                        ptr::write(
                                            callee_raw.add(p.dst_off as usize).cast::<u64>(),
                                            v,
                                        );
                                    }
                                    16 => {
                                        let v = ptr::read(
                                            base.add(p.src_off as usize).cast::<borrow::VmRef>(),
                                        );
                                        ptr::write(
                                            callee_raw
                                                .add(p.dst_off as usize)
                                                .cast::<borrow::VmRef>(),
                                            v,
                                        );
                                    }
                                    sz => {
                                        ptr::copy_nonoverlapping(
                                            base.add(p.src_off as usize),
                                            callee_raw.add(p.dst_off as usize),
                                            sz as usize,
                                        );
                                    }
                                }
                            }
                        }
                        self.state.frames.push(CallFrame {
                            function: call.function,
                            pc: 0,
                            base: callee_base,
                            mark,
                            depth,
                            return_action: ReturnAction::CopySlot {
                                dst_off: call.dst_off,
                                size: call.ret_size,
                            },
                        });
                        // Switch active frame in-place without leaving the hot loop.
                        frame_idx += 1;
                        base = callee_raw;
                        pc = 0;
                        compiled = &linked.compiled_functions[callee_fn_idx];
                        plan = callee_plan;
                        ops = compiled.ops.as_ref();
                        spans = compiled.spans.as_ref();
                        steps_table = compiled.straight_line_steps.as_ref();
                        charge_block_steps!(self, steps_table, spans, pc);
                    }
                    VmOp::CallValue { call_idx } => {
                        let call =
                            unsafe { *compiled.call_values.get_unchecked(call_idx as usize) };
                        self.state.frames[frame_idx].pc = pc as u32;
                        let args = &compiled.arg_lists[call.args_idx as usize];
                        let fast_switched = if call.callee_local != u32::MAX {
                            let local_slot = plan.local_slots[call.callee_local as usize];
                            if !unsafe {
                                raw_ops::bit_get(base.cast::<u64>(), local_slot.drop_bit_start)
                            } {
                                return Err(moved_local_error(spans[op_pc]));
                            }
                            let callable = unsafe {
                                &*base
                                    .add(local_slot.byte_offset as usize)
                                    .cast::<borrow::VmCallable>()
                            };
                            let fn_idx = callable.0.function;
                            let callee_plan = &linked.frame_plans[fn_idx];
                            if callable.0.bound_receiver.is_none()
                                && callable.0.capability.is_repeatable()
                                && callee_plan.is_fast_closure_frame
                                && args.len() == callable.0.parameter_count
                                && args.len() == callee_plan.parameter_count
                                && callable.0.captures.len() == callee_plan.capture_count
                            {
                                self.ensure_call_capacity(spans[op_pc])?;
                                let depth = (self.state.frames.len() + 1) as u16;
                                let (callee_base, mark) = self
                                    .state
                                    .stack
                                    .alloc_frame(callee_plan.total_bytes, spans[op_pc])?;
                                let callee_raw = callee_base.as_ptr();
                                if callee_plan.drop_flag_words == 1 {
                                    unsafe {
                                        ptr::write(
                                            callee_raw.cast::<u64>(),
                                            callee_plan.fast_entry_drop_mask,
                                        );
                                    }
                                }
                                for (i, cap) in callable.0.captures.iter().enumerate() {
                                    let cap_slot = callee_plan.local_slots[i];
                                    unsafe {
                                        ptr::write(
                                            callee_raw
                                                .add(cap_slot.byte_offset as usize)
                                                .cast::<Rc<borrow::CaptureCell>>(),
                                            Rc::clone(cap),
                                        );
                                    }
                                }
                                for (i, &arg) in args.iter().enumerate() {
                                    let param_slot =
                                        callee_plan.local_slots[callee_plan.capture_count + i];
                                    let size = linked.layout_table.get(param_slot.layout_id).size;
                                    unsafe {
                                        match size {
                                            4 => ptr::write(
                                                callee_raw
                                                    .add(param_slot.byte_offset as usize)
                                                    .cast::<u32>(),
                                                ptr::read(
                                                    base.add(arg.byte_offset as usize)
                                                        .cast::<u32>(),
                                                ),
                                            ),
                                            8 => ptr::write(
                                                callee_raw
                                                    .add(param_slot.byte_offset as usize)
                                                    .cast::<u64>(),
                                                ptr::read(
                                                    base.add(arg.byte_offset as usize)
                                                        .cast::<u64>(),
                                                ),
                                            ),
                                            0 => {}
                                            sz => ptr::copy_nonoverlapping(
                                                base.add(arg.byte_offset as usize),
                                                callee_raw.add(param_slot.byte_offset as usize),
                                                sz as usize,
                                            ),
                                        }
                                    }
                                }
                                let ret_size =
                                    linked.layout_table.get(callee_plan.return_layout).size as u16;
                                self.state.frames.push(CallFrame {
                                    function: fn_idx as u32,
                                    pc: 0,
                                    base: callee_base,
                                    mark,
                                    depth,
                                    return_action: if call.dst.drop_bit_len == 0 {
                                        ReturnAction::CopySlot {
                                            dst_off: call.dst.byte_offset,
                                            size: ret_size,
                                        }
                                    } else {
                                        ReturnAction::Register(call.dst)
                                    },
                                });
                                frame_idx += 1;
                                base = callee_raw;
                                pc = 0;
                                compiled = &linked.compiled_functions[fn_idx];
                                plan = callee_plan;
                                ops = compiled.ops.as_ref();
                                spans = compiled.spans.as_ref();
                                steps_table = compiled.straight_line_steps.as_ref();
                                charge_block_steps!(self, steps_table, spans, pc);
                                true
                            } else {
                                self.exec_take_local(
                                    base,
                                    plan,
                                    call.callee,
                                    call.callee_local,
                                    spans[op_pc],
                                )?;
                                self.exec_call_value(
                                    base,
                                    call.dst,
                                    call.callee,
                                    args,
                                    spans[op_pc],
                                )?;
                                false
                            }
                        } else {
                            self.exec_call_value(base, call.dst, call.callee, args, spans[op_pc])?;
                            false
                        };
                        if !fast_switched {
                            break;
                        }
                    }
                    VmOp::CallNativeRaw { call_idx } => {
                        let call =
                            unsafe { *compiled.raw_native_calls.get_unchecked(call_idx as usize) };
                        let frame_depth = self.state.frames[frame_idx].depth;
                        if !call.is_leaf {
                            self.state.frames[frame_idx].pc = pc as u32;
                        }
                        self.exec_call_native_raw(
                            base,
                            frame_depth,
                            call.dst,
                            unsafe { compiled.raw_natives.get_unchecked(call.plan_idx as usize) },
                            unsafe { compiled.arg_lists.get_unchecked(call.args_idx as usize) },
                            call.direct_arg0,
                            call.direct_arg1,
                            spans[op_pc],
                        )?;
                        if !call.is_leaf {
                            charge_block_steps!(self, steps_table, spans, pc);
                        }
                    }
                    VmOp::Return { slot_idx } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        match self.exec_return(
                            base,
                            compiled.return_slots[slot_idx as usize],
                            spans[op_pc],
                        )? {
                            ReturnOutcome::Value(value) => return Ok(Some(value)),
                            ReturnOutcome::RawDone => return Ok(None),
                            ReturnOutcome::Continue => {}
                        }
                        break;
                    }
                    VmOp::ReturnUnit => match self.state.frames[frame_idx].return_action {
                        ReturnAction::CopySlot { .. }
                        | ReturnAction::Register(SlotRef {
                            drop_bit_len: 0, ..
                        }) => {
                            let popped = self.state.frames.pop().unwrap();
                            self.state.stack.restore(popped.mark);
                            frame_idx -= 1;
                            let caller = &self.state.frames[frame_idx];
                            let caller_fn_idx = caller.function as usize;
                            base = caller.base.as_ptr();
                            pc = caller.pc as usize;
                            compiled = &linked.compiled_functions[caller_fn_idx];
                            plan = &linked.frame_plans[caller_fn_idx];
                            ops = compiled.ops.as_ref();
                            spans = compiled.spans.as_ref();
                            steps_table = compiled.straight_line_steps.as_ref();
                            charge_block_steps!(self, steps_table, spans, pc);
                        }
                        _ => {
                            self.state.frames[frame_idx].pc = pc as u32;
                            let src = SlotRef {
                                byte_offset: 0,
                                layout_id: plan.return_layout,
                                drop_bit_start: 0,
                                drop_bit_len: 0,
                            };
                            match self.exec_return(base, src, spans[op_pc])? {
                                ReturnOutcome::Value(value) => return Ok(Some(value)),
                                ReturnOutcome::RawDone => return Ok(None),
                                ReturnOutcome::Continue => {}
                            }
                            break;
                        }
                    },
                    VmOp::ReturnCopy4 { src_off } => {
                        match self.state.frames[frame_idx].return_action {
                            ReturnAction::CopySlot { dst_off, .. }
                            | ReturnAction::Register(SlotRef {
                                byte_offset: dst_off,
                                drop_bit_len: 0,
                                ..
                            }) => {
                                let val =
                                    unsafe { ptr::read(base.add(src_off as usize).cast::<u32>()) };
                                let popped = self.state.frames.pop().unwrap();
                                self.state.stack.restore(popped.mark);
                                frame_idx -= 1;
                                let caller = &self.state.frames[frame_idx];
                                let caller_fn_idx = caller.function as usize;
                                base = caller.base.as_ptr();
                                pc = caller.pc as usize;
                                unsafe {
                                    ptr::write(base.add(dst_off as usize).cast::<u32>(), val)
                                };
                                compiled = &linked.compiled_functions[caller_fn_idx];
                                plan = &linked.frame_plans[caller_fn_idx];
                                ops = compiled.ops.as_ref();
                                spans = compiled.spans.as_ref();
                                steps_table = compiled.straight_line_steps.as_ref();
                                charge_block_steps!(self, steps_table, spans, pc);
                            }
                            _ => {
                                self.state.frames[frame_idx].pc = pc as u32;
                                let src = SlotRef {
                                    byte_offset: src_off,
                                    layout_id: plan.return_layout,
                                    drop_bit_start: 0,
                                    drop_bit_len: 0,
                                };
                                match self.exec_return(base, src, spans[op_pc])? {
                                    ReturnOutcome::Value(value) => return Ok(Some(value)),
                                    ReturnOutcome::RawDone => return Ok(None),
                                    ReturnOutcome::Continue => {}
                                }
                                break;
                            }
                        }
                    }
                    VmOp::ReturnCopy8 { src_off } => {
                        match self.state.frames[frame_idx].return_action {
                            ReturnAction::CopySlot { dst_off, .. }
                            | ReturnAction::Register(SlotRef {
                                byte_offset: dst_off,
                                drop_bit_len: 0,
                                ..
                            }) => {
                                let val =
                                    unsafe { ptr::read(base.add(src_off as usize).cast::<u64>()) };
                                let popped = self.state.frames.pop().unwrap();
                                self.state.stack.restore(popped.mark);
                                frame_idx -= 1;
                                let caller = &self.state.frames[frame_idx];
                                let caller_fn_idx = caller.function as usize;
                                base = caller.base.as_ptr();
                                pc = caller.pc as usize;
                                unsafe {
                                    ptr::write(base.add(dst_off as usize).cast::<u64>(), val)
                                };
                                compiled = &linked.compiled_functions[caller_fn_idx];
                                plan = &linked.frame_plans[caller_fn_idx];
                                ops = compiled.ops.as_ref();
                                spans = compiled.spans.as_ref();
                                steps_table = compiled.straight_line_steps.as_ref();
                                charge_block_steps!(self, steps_table, spans, pc);
                            }
                            _ => {
                                self.state.frames[frame_idx].pc = pc as u32;
                                let src = SlotRef {
                                    byte_offset: src_off,
                                    layout_id: plan.return_layout,
                                    drop_bit_start: 0,
                                    drop_bit_len: 0,
                                };
                                match self.exec_return(base, src, spans[op_pc])? {
                                    ReturnOutcome::Value(value) => return Ok(Some(value)),
                                    ReturnOutcome::RawDone => return Ok(None),
                                    ReturnOutcome::Continue => {}
                                }
                                break;
                            }
                        }
                    }
                    VmOp::ReturnFastDropUnit => match self.state.frames[frame_idx].return_action {
                        ReturnAction::CopySlot { .. }
                        | ReturnAction::Register(SlotRef {
                            drop_bit_len: 0, ..
                        }) => {
                            unsafe { drop_fast_frame_slots(base, plan) };
                            let popped = self.state.frames.pop().unwrap();
                            self.state.stack.restore(popped.mark);
                            frame_idx -= 1;
                            let caller = &self.state.frames[frame_idx];
                            let caller_fn_idx = caller.function as usize;
                            base = caller.base.as_ptr();
                            pc = caller.pc as usize;
                            compiled = &linked.compiled_functions[caller_fn_idx];
                            plan = &linked.frame_plans[caller_fn_idx];
                            ops = compiled.ops.as_ref();
                            spans = compiled.spans.as_ref();
                            steps_table = compiled.straight_line_steps.as_ref();
                            charge_block_steps!(self, steps_table, spans, pc);
                        }
                        _ => {
                            self.state.frames[frame_idx].pc = pc as u32;
                            let src = SlotRef {
                                byte_offset: 0,
                                layout_id: plan.return_layout,
                                drop_bit_start: 0,
                                drop_bit_len: 0,
                            };
                            match self.exec_return(base, src, spans[op_pc])? {
                                ReturnOutcome::Value(value) => return Ok(Some(value)),
                                ReturnOutcome::RawDone => return Ok(None),
                                ReturnOutcome::Continue => {}
                            }
                            break;
                        }
                    },
                    VmOp::ReturnFastDrop4 { src_off } => {
                        match self.state.frames[frame_idx].return_action {
                            ReturnAction::CopySlot { dst_off, .. }
                            | ReturnAction::Register(SlotRef {
                                byte_offset: dst_off,
                                drop_bit_len: 0,
                                ..
                            }) => {
                                let val =
                                    unsafe { ptr::read(base.add(src_off as usize).cast::<u32>()) };
                                unsafe { drop_fast_frame_slots(base, plan) };
                                let popped = self.state.frames.pop().unwrap();
                                self.state.stack.restore(popped.mark);
                                frame_idx -= 1;
                                let caller = &self.state.frames[frame_idx];
                                let caller_fn_idx = caller.function as usize;
                                base = caller.base.as_ptr();
                                pc = caller.pc as usize;
                                unsafe {
                                    ptr::write(base.add(dst_off as usize).cast::<u32>(), val)
                                };
                                compiled = &linked.compiled_functions[caller_fn_idx];
                                plan = &linked.frame_plans[caller_fn_idx];
                                ops = compiled.ops.as_ref();
                                spans = compiled.spans.as_ref();
                                steps_table = compiled.straight_line_steps.as_ref();
                                charge_block_steps!(self, steps_table, spans, pc);
                            }
                            _ => {
                                self.state.frames[frame_idx].pc = pc as u32;
                                let src = SlotRef {
                                    byte_offset: src_off,
                                    layout_id: plan.return_layout,
                                    drop_bit_start: 0,
                                    drop_bit_len: 0,
                                };
                                match self.exec_return(base, src, spans[op_pc])? {
                                    ReturnOutcome::Value(value) => return Ok(Some(value)),
                                    ReturnOutcome::RawDone => return Ok(None),
                                    ReturnOutcome::Continue => {}
                                }
                                break;
                            }
                        }
                    }
                    VmOp::ReturnFastDrop8 { src_off } => {
                        match self.state.frames[frame_idx].return_action {
                            ReturnAction::CopySlot { dst_off, .. }
                            | ReturnAction::Register(SlotRef {
                                byte_offset: dst_off,
                                drop_bit_len: 0,
                                ..
                            }) => {
                                let val =
                                    unsafe { ptr::read(base.add(src_off as usize).cast::<u64>()) };
                                unsafe { drop_fast_frame_slots(base, plan) };
                                let popped = self.state.frames.pop().unwrap();
                                self.state.stack.restore(popped.mark);
                                frame_idx -= 1;
                                let caller = &self.state.frames[frame_idx];
                                let caller_fn_idx = caller.function as usize;
                                base = caller.base.as_ptr();
                                pc = caller.pc as usize;
                                unsafe {
                                    ptr::write(base.add(dst_off as usize).cast::<u64>(), val)
                                };
                                compiled = &linked.compiled_functions[caller_fn_idx];
                                plan = &linked.frame_plans[caller_fn_idx];
                                ops = compiled.ops.as_ref();
                                spans = compiled.spans.as_ref();
                                steps_table = compiled.straight_line_steps.as_ref();
                                charge_block_steps!(self, steps_table, spans, pc);
                            }
                            _ => {
                                self.state.frames[frame_idx].pc = pc as u32;
                                let src = SlotRef {
                                    byte_offset: src_off,
                                    layout_id: plan.return_layout,
                                    drop_bit_start: 0,
                                    drop_bit_len: 0,
                                };
                                match self.exec_return(base, src, spans[op_pc])? {
                                    ReturnOutcome::Value(value) => return Ok(Some(value)),
                                    ReturnOutcome::RawDone => return Ok(None),
                                    ReturnOutcome::Continue => {}
                                }
                                break;
                            }
                        }
                    }
                    VmOp::MatchFail => {
                        return Err(BytecodeError::new(
                            "non-exhaustive match reached at runtime",
                            spans[op_pc],
                        ));
                    }
                    VmOp::Cold { idx } => {
                        let cold = unsafe { compiled.cold_ops.get_unchecked(idx as usize) };
                        match self.exec_cold_op(
                            frame_idx,
                            base,
                            plan,
                            compiled,
                            cold,
                            pc,
                            spans[op_pc],
                        )? {
                            ops_cold::ColdOutcome::Continue => {
                                if cold.is_step_boundary() {
                                    charge_block_steps!(self, steps_table, spans, pc);
                                }
                            }
                            ops_cold::ColdOutcome::FrameChanged => break,
                            ops_cold::ColdOutcome::ReturnValue(value) => return Ok(Some(value)),
                            ops_cold::ColdOutcome::ReturnRawDone => return Ok(None),
                        }
                    }
                }
            }
        }
    }
}

#[inline(always)]
unsafe fn drop_fast_frame_slots(base: *mut u8, plan: &FramePlan) {
    let flags = unsafe { *base.cast::<u64>() };
    if flags == 0 {
        return;
    }
    if plan.capture_count > 0 {
        for &(off, bit) in &plan.fast_drop_offsets {
            if (flags & (1u64 << bit)) != 0 {
                unsafe {
                    ptr::drop_in_place(base.add(off as usize).cast::<Rc<borrow::CaptureCell>>());
                }
            }
        }
    } else {
        for &(off, bit) in &plan.fast_drop_offsets {
            if (flags & (1u64 << bit)) != 0 {
                unsafe { (*base.add(off as usize).cast::<borrow::VmRef>()).drop_ref() };
            }
        }
    }
}
