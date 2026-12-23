//! Zero-`Value` re-entrant VM calls for raw native callbacks and trait dispatch.

use std::rc::Rc;

use rils_native::LayoutId;

use super::*;
use crate::image::{
    LocalStorageKind,
    borrow::{CaptureCell, VmCallable},
    raw_ops,
};

impl VirtualMachine<'_> {
    /// Re-entrantly invokes bytecode function `function` on the active `VmStack`,
    /// consuming ownership of every initialized raw argument in `args` and writing
    /// the returned bytes directly into `dst_ptr`.
    ///
    /// # Safety
    /// Every `(ptr, layout_id)` in `args` must point to an initialized aligned value whose
    /// ownership is transferred to this call; `dst_ptr` must point to uninitialized aligned
    /// storage matching the callee's return layout.
    pub(in crate::image) unsafe fn call_fn_raw(
        &mut self,
        function: usize,
        args: &[(*const u8, LayoutId)],
        captures: &[Rc<CaptureCell>],
        dst_ptr: *mut u8,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let drop_all = |start: usize, layouts: &LayoutTable| {
            for &(src_ptr, layout_id) in &args[start..] {
                unsafe {
                    raw_ops::drop_fully_initialized(src_ptr.cast_mut(), layout_id, layouts);
                }
            }
        };

        let layouts = &self.linked.layout_table;
        if let Err(err) = self.ensure_call_capacity(span) {
            drop_all(0, layouts);
            return Err(err);
        }
        let Some(callee_fn) = self.linked.module.functions.get(function) else {
            drop_all(0, layouts);
            return Err(BytecodeError::new("function index is out of bounds", span));
        };
        if captures.len() != callee_fn.capture_count || args.len() != callee_fn.parameter_count {
            drop_all(0, layouts);
            return Err(BytecodeError::new(
                "re-entrant raw call signature mismatch",
                span,
            ));
        }
        let callee_plan = &self.linked.frame_plans[function];
        for (i, &(src_ptr, layout_id)) in args.iter().enumerate() {
            if let Err(err) = Self::validate_callable_param_raw(callee_fn, i, src_ptr, span) {
                drop_all(0, layouts);
                return Err(err);
            }
            let local_slot = callee_plan.local_slots[callee_plan.capture_count + i];
            if local_slot.storage_kind == LocalStorageKind::Captured
                && let Err(msg) =
                    unsafe { raw_ops::check_no_ref_escape(src_ptr, layout_id, 0, layouts) }
            {
                drop_all(0, layouts);
                return Err(BytecodeError::new(msg, span));
            }
        }

        let base_depth = self.state.frames.len();
        let (callee_base, mark, depth) = match self.alloc_and_init_frame(function, span) {
            Ok(frame) => frame,
            Err(err) => {
                drop_all(0, &self.linked.layout_table);
                return Err(err);
            }
        };
        self.state.frames.push(CallFrame {
            function: function as u32,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action: ReturnAction::RawSlot { dst_ptr },
        });

        let callee_raw = callee_base.as_ptr();
        let callee_plan = &self.linked.frame_plans[function];
        unsafe { Self::bind_frame_captures(callee_raw, callee_plan, captures) };
        for (i, &(src_ptr, layout_id)) in args.iter().enumerate() {
            if let Err(err) = unsafe {
                self.write_param_raw(callee_raw, callee_plan, i, src_ptr, layout_id, depth, span)
            } {
                drop_all(i, &self.linked.layout_table);
                self.pop_and_drop_frame();
                return Err(err);
            }
        }
        self.run_until_depth_raw(base_depth)
    }

    /// Re-entrantly invokes a Rils callable (`VmCallable` at `callable_ptr`) on the active
    /// `VmStack`, consuming ownership of every initialized raw argument in `args` and writing
    /// the returned bytes directly into `dst_ptr`.
    ///
    /// Note: `callable_ptr` itself is only borrowed by this helper; the caller drops the
    /// `VmCallable` slot afterwards.
    ///
    /// # Safety
    /// `callable_ptr` must point to an initialized `VmCallable`. Every `(ptr, layout_id)` in
    /// `args` must point to an initialized value whose ownership is transferred to this call,
    /// and `dst_ptr` must point to uninitialized aligned storage for the callable's return type.
    pub(in crate::image) unsafe fn call_callable_raw(
        &mut self,
        callable_ptr: *const u8,
        args: &[(*const u8, LayoutId)],
        dst_ptr: *mut u8,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let drop_all = |start: usize, layouts: &LayoutTable| {
            for &(src_ptr, layout_id) in &args[start..] {
                unsafe {
                    raw_ops::drop_fully_initialized(src_ptr.cast_mut(), layout_id, layouts);
                }
            }
        };

        let callable = unsafe { (&*callable_ptr.cast::<VmCallable>()).clone() };
        let fn_idx = callable.0.function;
        let layouts = &self.linked.layout_table;
        if let Err(err) = self.ensure_call_capacity(span) {
            drop_all(0, layouts);
            return Err(err);
        }
        if args.len() != callable.0.parameter_count {
            drop_all(0, layouts);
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
        let callee_fn = &self.linked.module.functions[fn_idx];
        let bound_count = usize::from(callable.0.bound_receiver.is_some());
        if callable.0.captures.len() != callee_fn.capture_count
            || bound_count + args.len() != callee_fn.parameter_count
        {
            drop_all(0, layouts);
            return Err(BytecodeError::new(
                "closure environment does not match function layout",
                span,
            ));
        }

        let bound_is_copy = callable.0.bound_receiver.as_ref().is_some_and(|b| unsafe {
            raw_ops::is_runtime_copy(b.data.as_ptr(), b.layout_id, layouts)
        });
        let callee_plan = &self.linked.frame_plans[fn_idx];
        if let Some(bound) = &callable.0.bound_receiver {
            if let Err(err) =
                Self::validate_callable_param_raw(callee_fn, 0, bound.data.as_ptr(), span)
            {
                drop_all(0, layouts);
                return Err(err);
            }
            let local_slot = callee_plan.local_slots[callee_plan.capture_count];
            if local_slot.storage_kind == LocalStorageKind::Captured
                && let Err(msg) = unsafe {
                    raw_ops::check_no_ref_escape(bound.data.as_ptr(), bound.layout_id, 0, layouts)
                }
            {
                drop_all(0, layouts);
                return Err(BytecodeError::new(msg, span));
            }
        }
        for (i, &(src_ptr, layout_id)) in args.iter().enumerate() {
            if let Err(err) =
                Self::validate_callable_param_raw(callee_fn, bound_count + i, src_ptr, span)
            {
                drop_all(0, layouts);
                return Err(err);
            }
            let local_slot = callee_plan.local_slots[callee_plan.capture_count + bound_count + i];
            if local_slot.storage_kind == LocalStorageKind::Captured
                && let Err(msg) =
                    unsafe { raw_ops::check_no_ref_escape(src_ptr, layout_id, 0, layouts) }
            {
                drop_all(0, layouts);
                return Err(BytecodeError::new(msg, span));
            }
        }

        let capability = callable.effective_capability();
        if let Err(msg) = callable.0.invocation.begin(capability) {
            drop_all(0, layouts);
            return Err(BytecodeError::new(msg, span));
        }

        let base_depth = self.state.frames.len();
        let (callee_base, mark, depth) = match self.alloc_and_init_frame(fn_idx, span) {
            Ok(frame) => frame,
            Err(err) => {
                drop_all(0, &self.linked.layout_table);
                return Err(err);
            }
        };
        self.state.frames.push(CallFrame {
            function: fn_idx as u32,
            pc: 0,
            base: callee_base,
            mark,
            depth,
            return_action: ReturnAction::RawSlot { dst_ptr },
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
                        drop_all(0, layouts);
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
                        drop_all(0, layouts);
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
                        drop_all(0, layouts);
                        self.pop_and_drop_frame();
                        return Err(err);
                    }
                }
            } else {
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
                    drop_all(0, layouts);
                    self.pop_and_drop_frame();
                    return Err(err);
                }
                if drop_bits > 0 {
                    unsafe { raw_ops::bits_clear_range(bound.drop_flags_ptr(), 0, drop_bits) };
                }
            }
        }

        for (i, &(src_ptr, layout_id)) in args.iter().enumerate() {
            if let Err(err) = unsafe {
                self.write_param_raw(
                    callee_raw,
                    callee_plan,
                    bound_count + i,
                    src_ptr,
                    layout_id,
                    depth,
                    span,
                )
            } {
                drop_all(i, &self.linked.layout_table);
                self.pop_and_drop_frame();
                return Err(err);
            }
        }
        drop(callable);
        self.run_until_depth_raw(base_depth)
    }
}
