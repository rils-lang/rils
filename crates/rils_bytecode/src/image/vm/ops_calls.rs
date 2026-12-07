//! Linear-stack call frames, direct/closure/method calls, returns, unwinding, and re-entrancy.

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_execution::value::Value;
use rils_native::LayoutId;

use super::*;
use crate::{
    image::{
        BytecodeFunction, FramePlan, LocalStorageKind, VmLayoutKind,
        borrow::{BorrowHeader, BoundReceiver, CaptureCell, VmCallable, VmCallableData},
        bridge::{self, SlotReadMode},
        raw_ops,
        vm_op::SlotRef,
    },
    types::Type,
};

pub(super) fn callable_signature(function: &BytecodeFunction, bound_count: usize) -> Type {
    Type::function(
        function.parameter_types[bound_count..].to_vec(),
        function.return_type.clone(),
    )
}

impl VirtualMachine<'_> {
    #[inline]
    pub(super) fn ensure_call_capacity(&self, span: Span) -> Result<(), BytecodeError> {
        let call_depth = self
            .state
            .frames
            .len()
            .saturating_sub(usize::from(self.state.root_is_module_entry));
        if call_depth >= self.state.max_call_depth {
            return Err(BytecodeError::new(
                format!(
                    "call stack exceeded the {} frame limit",
                    self.state.max_call_depth
                ),
                span,
            ));
        }
        if self.state.frames.len() + 1 >= usize::from(BorrowHeader::STATIC_DEPTH) {
            return Err(BytecodeError::new(
                "call stack exceeded maximum lexical borrow depth",
                span,
            ));
        }
        Ok(())
    }

    pub(in crate::image) fn alloc_and_init_frame(
        &mut self,
        function: usize,
        span: Span,
    ) -> Result<(NonNull<u8>, StackMark, u16), BytecodeError> {
        let plan = &self.linked.frame_plans[function];
        // Root frame has depth 1 so `depth - 1 == 0` blocks returning local refs from entry/root.
        let depth = (self.state.frames.len() + 1) as u16;
        let (base, mark) = self.state.stack.alloc_frame(plan.total_bytes, span)?;
        let raw_base = base.as_ptr();
        if plan.drop_flag_words > 0 {
            unsafe {
                ptr::write_bytes(raw_base, 0, usize::from(plan.drop_flag_words) * 8);
            }
        }
        if plan.borrow_header_count > 0 {
            let headers = unsafe {
                raw_base
                    .add(plan.borrow_headers_offset as usize)
                    .cast::<BorrowHeader>()
            };
            for (index, &spec) in plan.borrow_node_specs.iter().enumerate() {
                unsafe {
                    ptr::write(
                        headers.add(index),
                        BorrowHeader::with_coarse(depth, spec.parent_delta, spec.coarse_leaf),
                    );
                }
            }
        }
        Ok((base, mark, depth))
    }

    pub(super) unsafe fn bind_frame_captures(
        callee_base: *mut u8,
        callee_plan: &FramePlan,
        captures: &[Rc<CaptureCell>],
    ) {
        let flags = callee_base.cast::<u64>();
        for (index, cell) in captures.iter().enumerate() {
            let slot = callee_plan.local_slots[index];
            debug_assert_eq!(slot.storage_kind, LocalStorageKind::Captured);
            unsafe {
                ptr::write(
                    callee_base
                        .add(slot.byte_offset as usize)
                        .cast::<Rc<CaptureCell>>(),
                    Rc::clone(cell),
                );
                raw_ops::bit_set(flags, slot.drop_bit_start);
            }
        }
    }

    pub(super) fn validate_callable_param_raw(
        callee_fn: &BytecodeFunction,
        param_idx: usize,
        src_ptr: *const u8,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let Some(Some(required)) = callee_fn.parameter_capabilities.get(param_idx) else {
            return Ok(());
        };
        let expected = &callee_fn.parameter_types[param_idx];
        let callable = unsafe { &*src_ptr.cast::<VmCallable>() };
        if !callable.effective_capability().satisfies(*required)
            || &callable.0.signature != expected
        {
            return Err(BytecodeError::new(
                "callable argument does not satisfy the function signature or capture capability",
                span,
            ));
        }
        Ok(())
    }

    /// Writes raw initialized parameter bytes from `src_ptr` into parameter `param_idx` of `callee_base`.
    /// Caller clears source drop bits after moving.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn write_param_raw(
        &self,
        callee_base: *mut u8,
        callee_plan: &FramePlan,
        param_idx: usize,
        src_ptr: *const u8,
        src_layout_id: LayoutId,
        depth: u16,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let local_idx = callee_plan.capture_count + param_idx;
        let slot = callee_plan.local_slots[local_idx];
        let layouts = self.layouts();
        let layout = layouts.get(slot.layout_id);
        let flags = callee_base.cast::<u64>();
        let _ = src_layout_id;
        match slot.storage_kind {
            LocalStorageKind::Inline => {
                if layout.size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            src_ptr,
                            callee_base.add(slot.byte_offset as usize),
                            layout.size as usize,
                        );
                    }
                }
                if slot.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_set_range(flags, slot.drop_bit_start, slot.drop_bit_len);
                    }
                }
                Ok(())
            }
            LocalStorageKind::Captured => {
                let cell = CaptureCell::new_uninitialized(
                    slot.layout_id,
                    Rc::clone(&self.linked.layout_table),
                    callee_plan.local_mutability[local_idx],
                    depth,
                    span,
                )?;
                if layout.size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(src_ptr, cell.data_ptr(), layout.size as usize);
                    }
                }
                if layout.drop_bits > 0 {
                    unsafe {
                        raw_ops::bits_set_range(cell.drop_flags_ptr(), 0, layout.drop_bits);
                    }
                }
                cell.initialized.set(true);
                unsafe {
                    ptr::write(
                        callee_base
                            .add(slot.byte_offset as usize)
                            .cast::<Rc<CaptureCell>>(),
                        cell,
                    );
                    raw_ops::bit_set(flags, slot.drop_bit_start);
                }
                Ok(())
            }
            LocalStorageKind::ModuleSlot => Err(BytecodeError::new(
                "function parameter cannot be bound to a module slot",
                span,
            )),
        }
    }

    pub(in crate::image) fn pop_and_drop_frame(&mut self) {
        let frame = self
            .state
            .frames
            .pop()
            .expect("pop_and_drop_frame requires an active frame");
        let plan = &self.linked.frame_plans[frame.function as usize];
        let base = frame.base.as_ptr();
        let flags = base.cast::<u64>();
        let layouts = &self.linked.layout_table;

        if plan.drop_flag_words > 0 {
            for entry in &plan.reverse_register_drops {
                unsafe {
                    raw_ops::drop_in_place(
                        base.add(entry.byte_offset as usize),
                        entry.layout_id,
                        flags,
                        entry.drop_bit_start,
                        layouts,
                    );
                }
            }
            for entry in &plan.reverse_temp_drops {
                unsafe {
                    raw_ops::drop_in_place(
                        base.add(entry.byte_offset as usize),
                        entry.layout_id,
                        flags,
                        entry.drop_bit_start,
                        layouts,
                    );
                }
            }
            for entry in &plan.reverse_drop_order {
                if entry.captured {
                    if unsafe { raw_ops::bit_get(flags, entry.drop_bit_start) } {
                        unsafe {
                            raw_ops::bit_clear(flags, entry.drop_bit_start);
                            ptr::drop_in_place(
                                base.add(entry.byte_offset as usize)
                                    .cast::<Rc<CaptureCell>>(),
                            );
                        }
                    }
                } else {
                    unsafe {
                        raw_ops::drop_in_place(
                            base.add(entry.byte_offset as usize),
                            entry.layout_id,
                            flags,
                            entry.drop_bit_start,
                            layouts,
                        );
                    }
                }
            }
        }

        if plan.borrow_header_count > 0 {
            let headers = unsafe {
                base.add(plan.borrow_headers_offset as usize)
                    .cast::<BorrowHeader>()
            };
            unsafe {
                BorrowHeader::debug_assert_all_zero(headers, usize::from(plan.borrow_header_count));
            }
        }

        self.state.stack.restore(frame.mark);
    }

    pub(in crate::image) fn unwind_to(&mut self, base_depth: usize) {
        while self.state.frames.len() > base_depth {
            self.pop_and_drop_frame();
        }
    }

    pub(super) fn exec_call_direct(
        &mut self,
        caller_base: *mut u8,
        dst: SlotRef,
        function: u32,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        self.ensure_call_capacity(span)?;
        let fn_idx = function as usize;
        let callee_fn = &self.linked.module.functions[fn_idx];
        let callee_plan = &self.linked.frame_plans[fn_idx];
        let layouts = &self.linked.layout_table;

        // Pre-validate callable capabilities and captured-parameter reference escape before mutating.
        for (i, &arg) in args.iter().enumerate() {
            let src_ptr = unsafe { caller_base.add(arg.byte_offset as usize) };
            Self::validate_callable_param_raw(callee_fn, i, src_ptr, span)?;
            let local_slot = callee_plan.local_slots[callee_plan.capture_count + i];
            if local_slot.storage_kind == LocalStorageKind::Captured {
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, arg.layout_id, 0, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
            }
        }

        let (callee_base, mark, depth) = self.alloc_and_init_frame(fn_idx, span)?;
        self.state.frames.push(CallFrame {
            function,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action: ReturnAction::Register(dst),
        });

        let callee_raw = callee_base.as_ptr();
        let caller_flags = caller_base.cast::<u64>();
        let callee_plan = &self.linked.frame_plans[fn_idx];
        for (i, &arg) in args.iter().enumerate() {
            let src_ptr = unsafe { caller_base.add(arg.byte_offset as usize) };
            if let Err(err) = unsafe {
                self.write_param_raw(
                    callee_raw,
                    callee_plan,
                    i,
                    src_ptr,
                    arg.layout_id,
                    depth,
                    span,
                )
            } {
                self.pop_and_drop_frame();
                return Err(err);
            }
            if arg.drop_bit_len > 0 {
                unsafe {
                    raw_ops::bits_clear_range(caller_flags, arg.drop_bit_start, arg.drop_bit_len);
                }
            }
        }
        Ok(())
    }

    pub(super) fn exec_load_function(&self, base: *mut u8, dst: SlotRef, function: u32) {
        let fn_idx = function as usize;
        let callee = &self.linked.module.functions[fn_idx];
        let callable = VmCallable(Rc::new(VmCallableData {
            capability: callee.capability,
            invocation: Default::default(),
            function: fn_idx,
            name: callee.name.clone(),
            parameter_count: callee.parameter_count,
            signature: callable_signature(callee, 0),
            captures: Box::new([]),
            bound_receiver: None,
        }));
        unsafe {
            ptr::write(
                base.add(dst.byte_offset as usize).cast::<VmCallable>(),
                callable,
            );
            self.mark_slot_init(base, dst);
        }
    }

    pub(super) fn exec_bind_method(
        &self,
        base: *mut u8,
        dst: SlotRef,
        function: u32,
        receiver: SlotRef,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let fn_idx = function as usize;
        let callee = &self.linked.module.functions[fn_idx];
        let recv_ptr = unsafe { base.add(receiver.byte_offset as usize) };
        let bound = unsafe {
            BoundReceiver::from_moved(
                recv_ptr,
                receiver.layout_id,
                Rc::clone(&self.linked.layout_table),
                span,
            )?
        };
        if receiver.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_clear_range(
                    base.cast::<u64>(),
                    receiver.drop_bit_start,
                    receiver.drop_bit_len,
                );
            }
        }
        let callable = VmCallable(Rc::new(VmCallableData {
            capability: callee.capability,
            invocation: Default::default(),
            function: fn_idx,
            name: callee.name.clone(),
            parameter_count: callee.parameter_count - 1,
            signature: callable_signature(callee, 1),
            captures: Box::new([]),
            bound_receiver: Some(bound),
        }));
        unsafe {
            ptr::write(
                base.add(dst.byte_offset as usize).cast::<VmCallable>(),
                callable,
            );
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_create_closure(
        &self,
        base: *mut u8,
        plan: &FramePlan,
        dst: SlotRef,
        function: u32,
        capture_locals: &[u32],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let fn_idx = function as usize;
        let callee = &self.linked.module.functions[fn_idx];
        let flags = base.cast::<u64>();
        let mut captures = Vec::with_capacity(capture_locals.len());
        for &local in capture_locals {
            let slot = plan.local_slots[local as usize];
            if slot.storage_kind != LocalStorageKind::Captured
                || !unsafe { raw_ops::bit_get(flags, slot.drop_bit_start) }
            {
                return Err(BytecodeError::new(
                    "closure captured an uninitialized local",
                    span,
                ));
            }
            let cell = unsafe {
                Rc::clone(
                    &*base
                        .add(slot.byte_offset as usize)
                        .cast::<Rc<CaptureCell>>(),
                )
            };
            captures.push(cell);
        }
        let callable = VmCallable(Rc::new(VmCallableData {
            capability: callee.capability,
            invocation: Default::default(),
            function: fn_idx,
            name: callee.name.clone(),
            parameter_count: callee.parameter_count,
            signature: callable_signature(callee, 0),
            captures: captures.into_boxed_slice(),
            bound_receiver: None,
        }));
        unsafe {
            ptr::write(
                base.add(dst.byte_offset as usize).cast::<VmCallable>(),
                callable,
            );
            self.mark_slot_init(base, dst);
        }
        Ok(())
    }

    pub(super) fn exec_call_value(
        &mut self,
        caller_base: *mut u8,
        dst: SlotRef,
        callee_slot: SlotRef,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let caller_flags = caller_base.cast::<u64>();
        let callable = unsafe {
            if callee_slot.drop_bit_len > 0 {
                raw_ops::bits_clear_range(
                    caller_flags,
                    callee_slot.drop_bit_start,
                    callee_slot.drop_bit_len,
                );
            }
            ptr::read(
                caller_base
                    .add(callee_slot.byte_offset as usize)
                    .cast::<VmCallable>(),
            )
        };
        if args.len() != callable.0.parameter_count {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` expects {} arguments, found {}",
                    callable.0.name,
                    callable.0.parameter_count,
                    args.len()
                ),
                span,
            ));
        }
        self.ensure_call_capacity(span)?;

        let fn_idx = callable.0.function;
        let callee_fn = &self.linked.module.functions[fn_idx];
        let callee_plan = &self.linked.frame_plans[fn_idx];
        let layouts = &self.linked.layout_table;
        let bound_count = usize::from(callable.0.bound_receiver.is_some());

        if callable.0.captures.len() != callee_fn.capture_count {
            return Err(BytecodeError::new(
                "closure environment does not match function layout",
                span,
            ));
        }
        if bound_count + args.len() != callee_fn.parameter_count {
            return Err(BytecodeError::new(
                "bound function arguments do not match function layout",
                span,
            ));
        }

        // Fast path for non-bound closures/function values with inline bitwise-Copy params & no borrow headers.
        if bound_count == 0 && callee_plan.is_fast_closure_frame {
            callable
                .0
                .invocation
                .begin(callable.0.capability)
                .map_err(|msg| BytecodeError::new(msg, span))?;
            let depth = (self.state.frames.len() + 1) as u16;
            let (callee_base, mark) = self
                .state
                .stack
                .alloc_frame(callee_plan.total_bytes, span)?;
            let callee_raw = callee_base.as_ptr();
            if callee_plan.drop_flag_words > 0 {
                unsafe {
                    ptr::write_bytes(callee_raw, 0, usize::from(callee_plan.drop_flag_words) * 8);
                }
            }
            if !callable.0.captures.is_empty() {
                unsafe { Self::bind_frame_captures(callee_raw, callee_plan, &callable.0.captures) };
            }
            for (i, &arg) in args.iter().enumerate() {
                let param_slot = callee_plan.local_slots[callee_plan.capture_count + i];
                let size = layouts.get(param_slot.layout_id).size as usize;
                if size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            caller_base.add(arg.byte_offset as usize),
                            callee_raw.add(param_slot.byte_offset as usize),
                            size,
                        );
                    }
                }
            }
            self.state.frames.push(CallFrame {
                function: fn_idx as u32,
                pc: 0,
                base: callee_base,
                mark,
                depth,
                return_action: ReturnAction::Register(dst),
            });
            return Ok(());
        }

        let bound_is_copy = callable.0.bound_receiver.as_ref().is_some_and(|b| unsafe {
            raw_ops::is_runtime_copy(b.data.as_ptr(), b.layout_id, layouts)
        });
        if callable.0.bound_receiver.is_some()
            && !bound_is_copy
            && Rc::strong_count(&callable.0) > 1
        {
            return Err(BytecodeError::new(
                "cannot consume a shared method receiver",
                span,
            ));
        }

        // Pre-validate callable parameter capabilities and captured-param ref escapes.
        if let Some(bound) = &callable.0.bound_receiver {
            Self::validate_callable_param_raw(callee_fn, 0, bound.data.as_ptr(), span)?;
            let local_slot = callee_plan.local_slots[callee_plan.capture_count];
            if local_slot.storage_kind == LocalStorageKind::Captured {
                unsafe {
                    raw_ops::check_no_ref_escape(bound.data.as_ptr(), bound.layout_id, 0, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
            }
        }
        for (i, &arg) in args.iter().enumerate() {
            let param_idx = bound_count + i;
            let src_ptr = unsafe { caller_base.add(arg.byte_offset as usize) };
            Self::validate_callable_param_raw(callee_fn, param_idx, src_ptr, span)?;
            let local_slot = callee_plan.local_slots[callee_plan.capture_count + param_idx];
            if local_slot.storage_kind == LocalStorageKind::Captured {
                unsafe {
                    raw_ops::check_no_ref_escape(src_ptr, arg.layout_id, 0, layouts)
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                }
            }
        }

        callable
            .0
            .invocation
            .begin(callable.effective_capability())
            .map_err(|msg| BytecodeError::new(msg, span))?;

        let (callee_base, mark, depth) = self.alloc_and_init_frame(fn_idx, span)?;
        self.state.frames.push(CallFrame {
            function: fn_idx as u32,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action: ReturnAction::Register(dst),
        });

        let callee_raw = callee_base.as_ptr();
        let callee_plan = &self.linked.frame_plans[fn_idx];
        let layouts = &self.linked.layout_table;
        unsafe { Self::bind_frame_captures(callee_raw, callee_plan, &callable.0.captures) };

        if let Some(bound) = &callable.0.bound_receiver {
            if bound_is_copy {
                let param_slot = callee_plan.local_slots[callee_plan.capture_count];
                if param_slot.storage_kind == LocalStorageKind::Inline {
                    let dst_param = unsafe { callee_raw.add(param_slot.byte_offset as usize) };
                    if let Err(msg) = unsafe {
                        raw_ops::copy_in_place(
                            bound.data.as_ptr(),
                            dst_param,
                            bound.layout_id,
                            layouts,
                        )
                    } {
                        self.pop_and_drop_frame();
                        return Err(BytecodeError::new(msg, span));
                    }
                    if param_slot.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_set_range(
                                callee_raw.cast::<u64>(),
                                param_slot.drop_bit_start,
                                param_slot.drop_bit_len,
                            );
                        }
                    }
                } else {
                    let layout = layouts.get(bound.layout_id);
                    let mut tmp = vec![0u128; (layout.size as usize).div_ceil(16).max(1)];
                    let tmp_ptr = tmp.as_mut_ptr().cast::<u8>();
                    if let Err(msg) = unsafe {
                        raw_ops::copy_in_place(
                            bound.data.as_ptr(),
                            tmp_ptr,
                            bound.layout_id,
                            layouts,
                        )
                    } {
                        self.pop_and_drop_frame();
                        return Err(BytecodeError::new(msg, span));
                    }
                    if let Err(err) = unsafe {
                        self.write_param_raw(
                            callee_raw,
                            callee_plan,
                            0,
                            tmp_ptr,
                            bound.layout_id,
                            depth,
                            span,
                        )
                    } {
                        unsafe {
                            raw_ops::drop_fully_initialized(tmp_ptr, bound.layout_id, layouts)
                        };
                        self.pop_and_drop_frame();
                        return Err(err);
                    }
                }
            } else {
                // Move non-Copy bound receiver out of uniquely-owned `VmCallable`.
                let drop_bits = layouts.get(bound.layout_id).drop_bits;
                if let Err(err) = unsafe {
                    self.write_param_raw(
                        callee_raw,
                        callee_plan,
                        0,
                        bound.data.as_ptr(),
                        bound.layout_id,
                        depth,
                        span,
                    )
                } {
                    self.pop_and_drop_frame();
                    return Err(err);
                }
                if drop_bits > 0 {
                    unsafe { raw_ops::bits_clear_range(bound.drop_flags_ptr(), 0, drop_bits) };
                }
            }
        }

        for (i, &arg) in args.iter().enumerate() {
            let src_ptr = unsafe { caller_base.add(arg.byte_offset as usize) };
            if let Err(err) = unsafe {
                self.write_param_raw(
                    callee_raw,
                    callee_plan,
                    bound_count + i,
                    src_ptr,
                    arg.layout_id,
                    depth,
                    span,
                )
            } {
                self.pop_and_drop_frame();
                return Err(err);
            }
            if arg.drop_bit_len > 0 {
                unsafe {
                    raw_ops::bits_clear_range(caller_flags, arg.drop_bit_start, arg.drop_bit_len);
                }
            }
        }
        Ok(())
    }

    pub(super) fn exec_return(
        &mut self,
        base: *mut u8,
        src: SlotRef,
        span: Span,
    ) -> Result<ReturnOutcome, BytecodeError> {
        let src_ptr = unsafe { base.add(src.byte_offset as usize) };
        let cur_depth = self.frame().depth;
        unsafe {
            raw_ops::check_no_ref_escape(
                src_ptr,
                src.layout_id,
                cur_depth.saturating_sub(1),
                self.layouts(),
            )
            .map_err(|msg| BytecodeError::new(msg, span))?;
        }
        // Clear `src` drop bits BEFORE `finish_return_from_raw` transfers ownership and pops frame.
        if src.drop_bit_len > 0 {
            unsafe {
                raw_ops::bits_clear_range(base.cast::<u64>(), src.drop_bit_start, src.drop_bit_len);
            }
        }
        self.finish_return_from_raw(src_ptr, src.layout_id, span)
    }

    /// Transfers ownership of an initialized return value at `ret_ptr` (whose source drop bits
    /// have already been cleared) according to the active frame's `ReturnAction`, then pops
    /// and drops the active frame.
    pub(super) fn finish_return_from_raw(
        &mut self,
        ret_ptr: *mut u8,
        ret_layout_id: LayoutId,
        span: Span,
    ) -> Result<ReturnOutcome, BytecodeError> {
        let action = self.frame().return_action;
        match action {
            ReturnAction::Complete => {
                let value = match unsafe {
                    bridge::slot_to_value_mode(
                        ret_ptr,
                        ret_layout_id,
                        SlotReadMode::Move,
                        self.linked,
                    )
                } {
                    Ok(v) => v,
                    Err(msg) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(ret_ptr, ret_layout_id, self.layouts());
                        }
                        return Err(BytecodeError::new(msg, span));
                    }
                };
                self.pop_and_drop_frame();
                Ok(ReturnOutcome::Value(value))
            }
            ReturnAction::CopySlot { dst_off, size } => {
                let caller_idx = self.state.frames.len() - 2;
                let caller_base = self.state.frames[caller_idx].base.as_ptr();
                if size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            ret_ptr,
                            caller_base.add(dst_off as usize),
                            size as usize,
                        );
                    }
                }
                self.pop_and_drop_frame();
                Ok(ReturnOutcome::Continue)
            }
            ReturnAction::Register(dst) => {
                let caller_idx = self.state.frames.len() - 2;
                let caller_base = self.state.frames[caller_idx].base.as_ptr();
                let size = self.layouts().get(ret_layout_id).size as usize;
                if size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            ret_ptr,
                            caller_base.add(dst.byte_offset as usize),
                            size,
                        );
                    }
                }
                if dst.drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_set_range(
                            caller_base.cast::<u64>(),
                            dst.drop_bit_start,
                            dst.drop_bit_len,
                        );
                    }
                }
                self.pop_and_drop_frame();
                Ok(ReturnOutcome::Continue)
            }
            ReturnAction::RawSlot { dst_ptr } => {
                let size = self.layouts().get(ret_layout_id).size as usize;
                if size > 0 {
                    unsafe {
                        ptr::copy_nonoverlapping(ret_ptr, dst_ptr, size);
                    }
                }
                self.pop_and_drop_frame();
                Ok(ReturnOutcome::RawDone)
            }
            ReturnAction::IntoIterator { dst } => {
                let value = match unsafe {
                    bridge::slot_to_value_mode(
                        ret_ptr,
                        ret_layout_id,
                        SlotReadMode::Move,
                        self.linked,
                    )
                } {
                    Ok(v) => v,
                    Err(msg) => {
                        unsafe {
                            raw_ops::drop_fully_initialized(ret_ptr, ret_layout_id, self.layouts());
                        }
                        return Err(BytecodeError::new(msg, span));
                    }
                };
                self.pop_and_drop_frame();
                let iterator = self.script_iterator(value, span)?;
                let caller_base = self.frame().base.as_ptr();
                unsafe {
                    bridge::value_to_slot(
                        iterator,
                        caller_base.add(dst.byte_offset as usize),
                        dst.layout_id,
                        self.linked,
                    )
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                    self.mark_slot_init(caller_base, dst);
                }
                Ok(ReturnOutcome::Continue)
            }
            ReturnAction::IteratorNext {
                dst,
                some_target,
                none_target,
            } => {
                let caller_idx = self.state.frames.len() - 2;
                let caller_base = self.state.frames[caller_idx].base.as_ptr();
                let next_pc = match self.layouts().get(ret_layout_id).kind {
                    VmLayoutKind::Option { item, item_offset } => {
                        let tag = unsafe { *ret_ptr };
                        if tag == 1 {
                            let item_size = self.layouts().get(item).size as usize;
                            if item_size > 0 {
                                unsafe {
                                    ptr::copy_nonoverlapping(
                                        ret_ptr.add(item_offset as usize),
                                        caller_base.add(dst.byte_offset as usize),
                                        item_size,
                                    );
                                }
                            }
                            if dst.drop_bit_len > 0 {
                                unsafe {
                                    raw_ops::bits_set_range(
                                        caller_base.cast::<u64>(),
                                        dst.drop_bit_start,
                                        dst.drop_bit_len,
                                    );
                                }
                            }
                            some_target
                        } else {
                            none_target
                        }
                    }
                    _ => {
                        let value = unsafe {
                            bridge::slot_to_value_mode(
                                ret_ptr,
                                ret_layout_id,
                                SlotReadMode::Move,
                                self.linked,
                            )
                            .map_err(|msg| BytecodeError::new(msg, span))?
                        };
                        let item = crate::value::dynamic_option::take_owned_with_definitions(
                            value,
                            &self.linked.native_context.structs,
                            &self.linked.native_context.enums,
                        )
                        .map_err(|msg| BytecodeError::new(msg, span))?;
                        if let Some(item) = item {
                            unsafe {
                                bridge::value_to_slot(
                                    item,
                                    caller_base.add(dst.byte_offset as usize),
                                    dst.layout_id,
                                    self.linked,
                                )
                                .map_err(|msg| BytecodeError::new(msg, span))?;
                                self.mark_slot_init(caller_base, dst);
                            }
                            some_target
                        } else {
                            none_target
                        }
                    }
                };
                self.pop_and_drop_frame();
                self.frame_mut().pc = next_pc;
                Ok(ReturnOutcome::Continue)
            }
        }
    }

    pub(super) fn push_value_call(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
        captures: &[Rc<CaptureCell>],
        return_action: ReturnAction,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let callee = self
            .linked
            .module
            .functions
            .get(function)
            .ok_or_else(|| BytecodeError::new("function index is out of bounds", span))?;
        if captures.len() != callee.capture_count {
            return Err(BytecodeError::new(
                format!("function `{}` requires a closure environment", callee.name),
                callee.span,
            ));
        }
        if arguments.len() != callee.parameter_count {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` expects {} arguments, found {}",
                    callee.name,
                    callee.parameter_count,
                    arguments.len()
                ),
                span,
            ));
        }
        check_callable_value_arguments(callee, &arguments, span)?;

        let (callee_base, mark, depth) = self.alloc_and_init_frame(function, span)?;
        self.state.frames.push(CallFrame {
            function: function as u32,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action,
        });

        let callee_raw = callee_base.as_ptr();
        let callee_plan = &self.linked.frame_plans[function];
        unsafe { Self::bind_frame_captures(callee_raw, callee_plan, captures) };

        for (i, arg) in arguments.into_iter().enumerate() {
            let local_idx = callee_plan.capture_count + i;
            let slot = callee_plan.local_slots[local_idx];
            match slot.storage_kind {
                LocalStorageKind::Inline => {
                    let dst = unsafe { callee_raw.add(slot.byte_offset as usize) };
                    if let Err(msg) = unsafe {
                        bridge::value_to_slot_with_depth(arg, dst, slot.layout_id, self.linked, 0)
                    } {
                        self.pop_and_drop_frame();
                        return Err(BytecodeError::new(msg, span));
                    }
                    if slot.drop_bit_len > 0 {
                        unsafe {
                            raw_ops::bits_set_range(
                                callee_raw.cast::<u64>(),
                                slot.drop_bit_start,
                                slot.drop_bit_len,
                            );
                        }
                    }
                }
                LocalStorageKind::Captured => {
                    let cell = match CaptureCell::new_uninitialized(
                        slot.layout_id,
                        Rc::clone(&self.linked.layout_table),
                        callee_plan.local_mutability[local_idx],
                        depth,
                        span,
                    ) {
                        Ok(c) => c,
                        Err(err) => {
                            self.pop_and_drop_frame();
                            return Err(err);
                        }
                    };
                    if let Err(msg) = unsafe {
                        bridge::value_to_slot_with_depth(
                            arg,
                            cell.data_ptr(),
                            slot.layout_id,
                            self.linked,
                            0,
                        )
                    } {
                        self.pop_and_drop_frame();
                        return Err(BytecodeError::new(msg, span));
                    }
                    let drop_bits = self.layouts().get(slot.layout_id).drop_bits;
                    if drop_bits > 0 {
                        unsafe {
                            raw_ops::bits_set_range(cell.drop_flags_ptr(), 0, drop_bits);
                        }
                    }
                    cell.initialized.set(true);
                    unsafe {
                        ptr::write(
                            callee_raw
                                .add(slot.byte_offset as usize)
                                .cast::<Rc<CaptureCell>>(),
                            cell,
                        );
                        raw_ops::bit_set(callee_raw.cast::<u64>(), slot.drop_bit_start);
                    }
                }
                LocalStorageKind::ModuleSlot => {
                    self.pop_and_drop_frame();
                    return Err(BytecodeError::new(
                        "function parameter cannot be bound to a module slot",
                        span,
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn invoke_reentrant_value(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
        captures: &[Rc<CaptureCell>],
        span: Span,
    ) -> Result<Value, BytecodeError> {
        self.ensure_call_capacity(span)?;
        let base_depth = self.state.frames.len();
        self.push_value_call(function, arguments, captures, ReturnAction::Complete, span)?;
        self.run_until_depth(base_depth)
    }

    pub(in crate::image) fn invoke_native_callback(
        &mut self,
        function: &Value,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let Some(data) = function.as_callable::<VmCallableData>() else {
            return Err(BytecodeError::new(
                format!("{} is not callable", function.type_name()),
                span,
            ));
        };
        if arguments.len() != data.parameter_count {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` expects {} arguments, found {}",
                    data.name,
                    data.parameter_count,
                    arguments.len()
                ),
                span,
            ));
        }
        let callee = &self.linked.module.functions[data.function];
        let bound_count = usize::from(data.bound_receiver.is_some());
        if data.captures.len() != callee.capture_count
            || bound_count + arguments.len() != callee.parameter_count
        {
            return Err(BytecodeError::new(
                "closure environment does not match function layout",
                span,
            ));
        }
        let call_arguments = if let Some(bound) = &data.bound_receiver {
            let receiver_val = unsafe {
                bridge::slot_to_value_mode(
                    bound.data.as_ptr(),
                    bound.layout_id,
                    SlotReadMode::Snapshot,
                    self.linked,
                )
                .map_err(|msg| BytecodeError::new(msg, span))?
            };
            let mut all = Vec::with_capacity(1 + arguments.len());
            all.push(receiver_val);
            all.extend(arguments);
            all
        } else {
            arguments
        };
        check_callable_value_arguments(callee, &call_arguments, span)?;
        let capability = rils_execution::value::callable::CallTarget::capability(data.as_ref());
        data.invocation
            .begin(capability)
            .map_err(|msg| BytecodeError::new(msg, span))?;
        self.invoke_reentrant_value(data.function, call_arguments, &data.captures, span)
    }

    pub(super) fn script_iterator(&self, value: Value, span: Span) -> Result<Value, BytecodeError> {
        if rils_execution::value::native_ops::is_iterator(&value) {
            return Ok(value);
        }
        let methods = self.iterator_methods(&value).ok_or_else(|| {
            BytecodeError::new(
                format!("{} does not implement Iterator", value.type_name()),
                span,
            )
        })?;
        let next_function = methods.next.ok_or_else(|| {
            BytecodeError::new(
                format!("{} does not implement Iterator", value.type_name()),
                span,
            )
        })?;
        let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        storage.borrow_mut().initialize(value);
        Ok(Value::from_bytecode_iterator(BytecodeIteratorValue {
            storage,
            next_function,
        }))
    }

    pub(super) fn iterator_methods(&self, value: &Value) -> Option<BytecodeIteratorMethods> {
        let ty = Type::of_value(value)?;
        let name = match &ty {
            Type::Named { name, .. } => name,
            _ => return None,
        };
        self.linked
            .module
            .iterators
            .get(&ty.to_string())
            .or_else(|| self.linked.module.iterators.get(name))
            .cloned()
    }

    pub(super) fn push_script_call(
        &mut self,
        function: usize,
        arguments: Vec<Value>,
        return_action: ReturnAction,
        span: Span,
    ) -> Result<(), BytecodeError> {
        self.ensure_call_capacity(span)?;
        let callee = &self.linked.module.functions[function];
        if callee.capture_count != 0 || callee.parameter_count != arguments.len() {
            return Err(BytecodeError::new("invalid iterator method layout", span));
        }
        self.push_value_call(function, arguments, &[], return_action, span)
    }
}

pub(super) fn check_callable_value_arguments(
    function: &BytecodeFunction,
    arguments: &[Value],
    span: Span,
) -> Result<(), BytecodeError> {
    for ((required, expected), value) in function
        .parameter_capabilities
        .iter()
        .zip(&function.parameter_types)
        .zip(arguments)
    {
        let Some(required) = required else {
            continue;
        };
        if !value
            .callable()
            .is_some_and(|callable| callable.capability().satisfies(*required))
            || Type::of_value(value).as_ref() != Some(expected)
        {
            return Err(BytecodeError::new(
                "callable argument does not satisfy the function signature or capture capability",
                span,
            ));
        }
    }
    Ok(())
}
