//! Out-of-line cold instruction dispatch for [`ColdOp`] so the hot `VmOp` loop stays compact in icache.

use std::ptr;

use super::*;
use crate::image::{
    FramePlan, borrow,
    vm_op::{ColdOp, CompiledFunction},
};

pub(super) enum ColdOutcome {
    Continue,
    FrameChanged,
    ReturnValue(Value),
    ReturnRawDone,
}

impl VirtualMachine<'_> {
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_cold_op(
        &mut self,
        frame_idx: usize,
        base: *mut u8,
        plan: &FramePlan,
        compiled: &CompiledFunction,
        cold: &ColdOp,
        next_pc: usize,
        span: Span,
    ) -> Result<ColdOutcome, BytecodeError> {
        match *cold {
            ColdOp::LoadString { dst, str_idx } => unsafe {
                ptr::write(
                    base.add(dst.byte_offset as usize).cast::<String>(),
                    compiled.strings[str_idx as usize].clone(),
                );
                self.mark_slot_init(base, dst);
            },
            ColdOp::LoadStrLit { dst, str_idx } => unsafe {
                let text = compiled.strings[str_idx as usize].as_str();
                ptr::write(
                    base.add(dst.byte_offset as usize)
                        .cast::<borrow::VmStrRef>(),
                    borrow::VmStrRef::new_static(text),
                );
                self.mark_slot_init(base, dst);
            },
            ColdOp::InitLocal {
                local,
                src,
                module_slot,
            } => {
                self.exec_init_local(base, plan, local, src, module_slot, span)?;
            }
            ColdOp::StoreLocal { local, src } => {
                self.exec_store_local(base, plan, local, src, span)?;
            }
            ColdOp::TakeLocal { dst, local } => {
                self.exec_take_local(base, plan, dst, local, span)?;
            }
            ColdOp::BindModuleLocal { local, slot } => {
                self.exec_bind_module_local(base, plan, local, slot, span)?;
            }
            ColdOp::DropRegister { reg } => {
                self.exec_drop_register(base, reg);
            }
            ColdOp::BorrowLocal {
                dst,
                local,
                mutable,
            } => {
                self.exec_borrow_local(base, plan, dst, local, mutable, span)?;
            }
            ColdOp::BorrowTemp {
                dst,
                src,
                temp_slot,
                mutable,
            } => {
                self.exec_borrow_temp(base, plan, dst, src, temp_slot, mutable, span)?;
            }
            ColdOp::Reborrow { dst, src, mutable } => {
                self.exec_reborrow(base, dst, src, mutable, span)?;
            }
            ColdOp::CoerceStr { dst, src } => {
                self.exec_coerce_str(base, dst, src, span)?;
            }
            ColdOp::CoerceSlice { dst, src, mutable } => {
                self.exec_coerce_slice(base, dst, src, mutable, span)?;
            }
            ColdOp::FollowRef { dst, src } => {
                self.exec_follow_ref(base, dst, src, span)?;
            }
            ColdOp::Deref { dst, src } => {
                self.exec_deref(base, dst, src, span)?;
            }
            ColdOp::StoreDeref { ref_slot, src } => {
                self.exec_store_deref(base, ref_slot, src, span)?;
            }
            ColdOp::TakePlace { dst, place_idx } => {
                let place = &compiled.places[place_idx as usize];
                self.exec_take_place(base, plan, dst, place, span)?;
            }
            ColdOp::StorePlace { place_idx, src } => {
                let place = &compiled.places[place_idx as usize];
                self.exec_store_place(base, plan, place, src, span)?;
            }
            ColdOp::BorrowPlace {
                dst,
                place_idx,
                mutable,
            } => {
                let place = &compiled.places[place_idx as usize];
                self.exec_borrow_place(base, plan, dst, place, mutable, span)?;
            }
            ColdOp::ConstructStruct { dst, args_idx } => {
                self.exec_construct_struct(
                    base,
                    dst,
                    &compiled.arg_lists[args_idx as usize],
                    span,
                )?;
            }
            ColdOp::ConstructEnum {
                dst,
                variant,
                args_idx,
            } => {
                self.exec_construct_enum(
                    base,
                    dst,
                    variant,
                    &compiled.arg_lists[args_idx as usize],
                    span,
                )?;
            }
            ColdOp::BuildTuple { dst, args_idx } => {
                self.exec_build_tuple(base, dst, &compiled.arg_lists[args_idx as usize], span)?;
            }
            ColdOp::BuildArray { dst, args_idx } => {
                self.exec_build_array(base, dst, &compiled.arg_lists[args_idx as usize], span)?;
            }
            ColdOp::BuildRepeatArray {
                dst,
                val,
                count_off,
            } => {
                self.exec_build_repeat_array(base, dst, val, count_off, span)?;
            }
            ColdOp::BuildRange { dst, start, end } => {
                self.exec_build_range(base, dst, start, end, span)?;
            }
            ColdOp::BuildOptionNone { dst } => {
                self.exec_build_option_none(base, dst);
            }
            ColdOp::BuildOptionSome {
                dst,
                src,
                item_offset,
            } => {
                self.exec_build_option_some(base, dst, src, item_offset);
            }
            ColdOp::BuildResultOk {
                dst,
                src,
                payload_offset,
            } => {
                self.exec_build_result_ok(base, dst, src, payload_offset);
            }
            ColdOp::BuildResultErr {
                dst,
                src,
                payload_offset,
            } => {
                self.exec_build_result_err(base, dst, src, payload_offset);
            }
            ColdOp::ReadTag {
                dst_off,
                src,
                type_id,
            } => {
                self.exec_read_tag(base, dst_off, src, type_id, span)?;
            }
            ColdOp::ProjectField {
                dst,
                src,
                type_id,
                variant,
                field,
                access,
            } => {
                self.exec_project_field(base, dst, src, type_id, variant, field, access, span)?;
            }
            ColdOp::LoadFunction { dst, function } => {
                self.exec_load_function(base, dst, function);
            }
            ColdOp::BindMethod {
                dst,
                function,
                receiver,
            } => {
                self.exec_bind_method(base, dst, function, receiver, span)?;
            }
            ColdOp::CreateClosure {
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
                    span,
                )?;
            }
            ColdOp::CallValue {
                dst,
                callee,
                args_idx,
            } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                self.exec_call_value(
                    base,
                    dst,
                    callee,
                    &compiled.arg_lists[args_idx as usize],
                    span,
                )?;
                return Ok(ColdOutcome::FrameChanged);
            }
            ColdOp::CallNative {
                dst,
                import,
                args_idx,
            } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                self.exec_call_native(
                    base,
                    dst,
                    import,
                    &compiled.arg_lists[args_idx as usize],
                    span,
                )?;
            }
            ColdOp::CallImport {
                dst,
                import,
                args_idx,
            } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                self.exec_call_import(
                    base,
                    dst,
                    import,
                    &compiled.arg_lists[args_idx as usize],
                    span,
                )?;
            }
            ColdOp::UnaryFallback { dst, op, operand } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                self.exec_unary_fallback(base, dst, op, operand, span)?;
            }
            ColdOp::BinaryFallback {
                dst,
                left,
                op,
                right,
            } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                self.exec_binary_fallback(base, dst, left, op, right, span)?;
            }
            ColdOp::IntoIterator { dst, src } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                let depth_before = self.state.frames.len();
                self.exec_into_iterator(base, dst, src, span)?;
                if self.state.frames.len() != depth_before {
                    return Ok(ColdOutcome::FrameChanged);
                }
            }
            ColdOp::TryResult { dst, src } => {
                self.state.frames[frame_idx].pc = next_pc as u32;
                let depth_before = self.state.frames.len();
                match self.exec_try_result(base, dst, src, span)? {
                    ReturnOutcome::Value(value) => return Ok(ColdOutcome::ReturnValue(value)),
                    ReturnOutcome::RawDone => return Ok(ColdOutcome::ReturnRawDone),
                    ReturnOutcome::Continue => {}
                }
                if self.state.frames.len() != depth_before {
                    return Ok(ColdOutcome::FrameChanged);
                }
            }
        }
        Ok(ColdOutcome::Continue)
    }
}
