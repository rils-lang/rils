//! Zero-`Value` linear-stack virtual machine executing flat `VmOp` streams over `VmStack`.

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use super::*;
use crate::image::{
    borrow::ModuleSlots,
    instance::LinkedBytecodeInner,
    vm_op::{SlotRef, VmOp},
    vm_stack::{StackMark, VmStack},
};

mod ops_aggregates;
pub(super) mod ops_bridge;
mod ops_calls;
mod ops_memory;
mod ops_numeric;
mod ops_places;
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
            let frame_idx = self.state.frames.len() - 1;
            let fn_idx = self.state.frames[frame_idx].function as usize;
            let base = self.state.frames[frame_idx].base.as_ptr();
            let mut pc = self.state.frames[frame_idx].pc as usize;
            let compiled = &linked.compiled_functions[fn_idx];
            let plan = &linked.frame_plans[fn_idx];
            let ops = &compiled.ops;
            let spans = &compiled.spans;

            // Tight intra-frame hot dispatch loop keeping `pc`, `base`, and `ops` in registers.
            loop {
                let Some(&op) = ops.get(pc) else {
                    let func = &linked.module.functions[fn_idx];
                    return Err(BytecodeError::new(
                        format!("instruction pointer is out of bounds in `{}`", func.name),
                        func.span,
                    ));
                };
                let step = self.state.steps + 1;
                if step > self.state.max_steps {
                    return Err(BytecodeError::new(
                        format!(
                            "bytecode execution exceeded the {} step limit",
                            self.state.max_steps
                        ),
                        spans[pc],
                    ));
                }
                self.state.steps = step;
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
                    VmOp::LoadString { dst, str_idx } => unsafe {
                        ptr::write(
                            base.add(dst.byte_offset as usize).cast::<String>(),
                            compiled.strings[str_idx as usize].clone(),
                        );
                        self.mark_slot_init(base, dst);
                    },
                    VmOp::LoadStrLit { dst, str_idx } => unsafe {
                        let text = compiled.strings[str_idx as usize].as_str();
                        ptr::write(
                            base.add(dst.byte_offset as usize)
                                .cast::<borrow::VmStrRef>(),
                            borrow::VmStrRef::new_static(text),
                        );
                        self.mark_slot_init(base, dst);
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
                    VmOp::AddI32 {
                        dst_off,
                        left_off,
                        right_off,
                    } => unsafe {
                        let a = ptr::read(base.add(left_off as usize).cast::<i32>());
                        let b = ptr::read(base.add(right_off as usize).cast::<i32>());
                        let Some(res) = a.checked_add(b) else {
                            return Err(BytecodeError::new("integer overflow", spans[op_pc]));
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
                            return Err(BytecodeError::new("integer overflow", spans[op_pc]));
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
                            return Err(BytecodeError::new("integer overflow", spans[op_pc]));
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
                            return Err(BytecodeError::new("division by zero", spans[op_pc]));
                        }
                        let Some(res) = a.checked_rem(b) else {
                            return Err(BytecodeError::new("integer overflow", spans[op_pc]));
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
                    }
                    VmOp::SwitchTag {
                        tag_off,
                        table_idx,
                        default,
                    } => {
                        let disc = unsafe { ptr::read(base.add(tag_off as usize).cast::<u32>()) };
                        let table = &compiled.switch_tables[table_idx as usize];
                        pc = table
                            .iter()
                            .find_map(|&(case, target)| (case == disc).then_some(target))
                            .unwrap_or(default) as usize;
                    }
                    VmOp::InitLocal {
                        local,
                        src,
                        module_slot,
                    } => {
                        self.exec_init_local(base, plan, local, src, module_slot, spans[op_pc])?;
                    }
                    VmOp::StoreLocal { local, src } => {
                        self.exec_store_local(base, plan, local, src, spans[op_pc])?;
                    }
                    VmOp::TakeLocal { dst, local } => {
                        self.exec_take_local(base, plan, dst, local, spans[op_pc])?;
                    }
                    VmOp::BindModuleLocal { local, slot } => {
                        self.exec_bind_module_local(base, plan, local, slot, spans[op_pc])?;
                    }
                    VmOp::DropLocal { local } => {
                        self.exec_drop_local(base, plan, local);
                    }
                    VmOp::DropRegister { reg } => {
                        self.exec_drop_register(base, reg);
                    }
                    VmOp::BorrowLocal {
                        dst,
                        local,
                        mutable,
                    } => {
                        self.exec_borrow_local(base, plan, dst, local, mutable, spans[op_pc])?;
                    }
                    VmOp::BorrowTemp {
                        dst,
                        src,
                        temp_slot,
                        mutable,
                    } => {
                        self.exec_borrow_temp(
                            base,
                            plan,
                            dst,
                            src,
                            temp_slot,
                            mutable,
                            spans[op_pc],
                        )?;
                    }
                    VmOp::Reborrow { dst, src, mutable } => {
                        self.exec_reborrow(base, dst, src, mutable, spans[op_pc])?;
                    }
                    VmOp::CoerceStr { dst, src } => {
                        self.exec_coerce_str(base, dst, src, spans[op_pc])?;
                    }
                    VmOp::CoerceSlice { dst, src, mutable } => {
                        self.exec_coerce_slice(base, dst, src, mutable, spans[op_pc])?;
                    }
                    VmOp::FollowRef { dst, src } => {
                        self.exec_follow_ref(base, dst, src, spans[op_pc])?;
                    }
                    VmOp::Deref { dst, src } => {
                        self.exec_deref(base, dst, src, spans[op_pc])?;
                    }
                    VmOp::StoreDeref { ref_slot, src } => {
                        self.exec_store_deref(base, ref_slot, src, spans[op_pc])?;
                    }
                    VmOp::TakePlace { dst, place_idx } => {
                        let place = &compiled.places[place_idx as usize];
                        self.exec_take_place(base, plan, dst, place, spans[op_pc])?;
                    }
                    VmOp::StorePlace { place_idx, src } => {
                        let place = &compiled.places[place_idx as usize];
                        self.exec_store_place(base, plan, place, src, spans[op_pc])?;
                    }
                    VmOp::BorrowPlace {
                        dst,
                        place_idx,
                        mutable,
                    } => {
                        let place = &compiled.places[place_idx as usize];
                        self.exec_borrow_place(base, plan, dst, place, mutable, spans[op_pc])?;
                    }
                    VmOp::ConstructStruct { dst, args_idx } => {
                        self.exec_construct_struct(
                            base,
                            dst,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::ConstructEnum {
                        dst,
                        variant,
                        args_idx,
                    } => {
                        self.exec_construct_enum(
                            base,
                            dst,
                            variant,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::BuildTuple { dst, args_idx } => {
                        self.exec_build_tuple(
                            base,
                            dst,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::BuildArray { dst, args_idx } => {
                        self.exec_build_array(
                            base,
                            dst,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::BuildRepeatArray {
                        dst,
                        val,
                        count_off,
                    } => {
                        self.exec_build_repeat_array(base, dst, val, count_off, spans[op_pc])?;
                    }
                    VmOp::BuildRange { dst, start, end } => {
                        self.exec_build_range(base, dst, start, end, spans[op_pc])?;
                    }
                    VmOp::BuildOptionNone { dst } => {
                        self.exec_build_option_none(base, dst);
                    }
                    VmOp::BuildOptionSome {
                        dst,
                        src,
                        item_offset,
                    } => {
                        self.exec_build_option_some(base, dst, src, item_offset);
                    }
                    VmOp::BuildResultOk {
                        dst,
                        src,
                        payload_offset,
                    } => {
                        self.exec_build_result_ok(base, dst, src, payload_offset);
                    }
                    VmOp::BuildResultErr {
                        dst,
                        src,
                        payload_offset,
                    } => {
                        self.exec_build_result_err(base, dst, src, payload_offset);
                    }
                    VmOp::ReadTag {
                        dst_off,
                        src,
                        type_id,
                    } => {
                        self.exec_read_tag(base, dst_off, src, type_id, spans[op_pc])?;
                    }
                    VmOp::ProjectField {
                        dst,
                        src,
                        type_id,
                        variant,
                        field,
                        access,
                    } => {
                        self.exec_project_field(
                            base,
                            dst,
                            src,
                            type_id,
                            variant,
                            field,
                            access,
                            spans[op_pc],
                        )?;
                    }
                    VmOp::LoadFunction { dst, function } => {
                        self.exec_load_function(base, dst, function);
                    }
                    VmOp::BindMethod {
                        dst,
                        function,
                        receiver,
                    } => {
                        self.exec_bind_method(base, dst, function, receiver, spans[op_pc])?;
                    }
                    VmOp::CreateClosure {
                        dst,
                        function,
                        captures_idx,
                    } => {
                        self.exec_create_closure(
                            base,
                            plan,
                            dst,
                            function,
                            &compiled.capture_lists[captures_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::CallDirect {
                        dst,
                        function,
                        args_idx,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_direct(
                            base,
                            dst,
                            function,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                        break;
                    }
                    VmOp::CallValue {
                        dst,
                        callee,
                        args_idx,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_value(
                            base,
                            dst,
                            callee,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                        break;
                    }
                    VmOp::CallNative {
                        dst,
                        import,
                        args_idx,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_native(
                            base,
                            dst,
                            import,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::CallNativeRaw {
                        dst,
                        plan_idx,
                        args_idx,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_native_raw(
                            base,
                            dst,
                            &compiled.raw_natives[plan_idx as usize],
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::CallImport {
                        dst,
                        import,
                        args_idx,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_call_import(
                            base,
                            dst,
                            import,
                            &compiled.arg_lists[args_idx as usize],
                            spans[op_pc],
                        )?;
                    }
                    VmOp::UnaryFallback { dst, op, operand } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_unary_fallback(base, dst, op, operand, spans[op_pc])?;
                    }
                    VmOp::BinaryFallback {
                        dst,
                        left,
                        op,
                        right,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        self.exec_binary_fallback(base, dst, left, op, right, spans[op_pc])?;
                    }
                    VmOp::IntoIterator { dst, src } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        let depth_before = self.state.frames.len();
                        self.exec_into_iterator(base, dst, src, spans[op_pc])?;
                        if self.state.frames.len() != depth_before {
                            break;
                        }
                    }
                    VmOp::IteratorNext {
                        iter,
                        dst,
                        some_target,
                        none_target,
                    } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        let depth_before = self.state.frames.len();
                        self.exec_iterator_next(
                            base,
                            iter,
                            dst,
                            some_target,
                            none_target,
                            spans[op_pc],
                        )?;
                        if self.state.frames.len() != depth_before {
                            break;
                        }
                        pc = self.state.frames[frame_idx].pc as usize;
                    }
                    VmOp::TryResult { dst, src } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        let depth_before = self.state.frames.len();
                        match self.exec_try_result(base, dst, src, spans[op_pc])? {
                            ReturnOutcome::Value(value) => return Ok(Some(value)),
                            ReturnOutcome::RawDone => return Ok(None),
                            ReturnOutcome::Continue => {}
                        }
                        if self.state.frames.len() != depth_before {
                            break;
                        }
                    }
                    VmOp::Return { src } => {
                        self.state.frames[frame_idx].pc = pc as u32;
                        match self.exec_return(base, src, spans[op_pc])? {
                            ReturnOutcome::Value(value) => return Ok(Some(value)),
                            ReturnOutcome::RawDone => return Ok(None),
                            ReturnOutcome::Continue => {}
                        }
                        break;
                    }
                    VmOp::MatchFail => {
                        return Err(BytecodeError::new(
                            "non-exhaustive match reached at runtime",
                            spans[op_pc],
                        ));
                    }
                }
            }
        }
    }
}
