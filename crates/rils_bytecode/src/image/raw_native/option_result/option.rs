//! Link-time raw plans and execution for `Option<T>`.

use std::ptr;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    borrow::{BorrowHeader, VmCallable, VmRef, VmStrRef},
    raw_ops,
    vm_op::SlotRef,
};

use super::{OptionResultPlan, clear_slot_bits};

pub(super) fn link_option(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<OptionResultPlan> {
    match member_name {
        "default"
            if args.is_empty()
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Option { .. }) =>
        {
            Some(OptionResultPlan::OptionDefault)
        }
        "is_some" | "is_none" if args.len() == 1 => {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(inner).kind, VmLayoutKind::Option { .. })
                || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
            {
                return None;
            }
            if member_name == "is_some" {
                Some(OptionResultPlan::OptionIsSome { fallback_import })
            } else {
                Some(OptionResultPlan::OptionIsNone { fallback_import })
            }
        }
        "unwrap" if args.len() == 1 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if item != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::OptionUnwrap {
                item_offset,
                item_size: layouts.get(item).size,
            })
        }
        "expect" if args.len() == 2 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if item != dst.layout_id
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::StrRef)
            {
                return None;
            }
            Some(OptionResultPlan::OptionExpect {
                item_offset,
                item_size: layouts.get(item).size,
            })
        }
        "unwrap_or" if args.len() == 2 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if item != dst.layout_id || args[1].layout_id != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::OptionUnwrapOr {
                item_offset,
                item_size: layouts.get(item).size,
            })
        }
        "unwrap_or_else" if args.len() == 2 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if item != dst.layout_id
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionUnwrapOrElse {
                item_offset,
                item_size: layouts.get(item).size,
            })
        }
        "ok_or" if args.len() == 2 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset: res_payload_offset,
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if ok != item || err != args[1].layout_id {
                return None;
            }
            Some(OptionResultPlan::OptionOkOr {
                item_offset,
                item_size: layouts.get(item).size,
                res_payload_offset,
            })
        }
        "ok_or_else" if args.len() == 2 => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                ok,
                payload_offset: res_payload_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if ok != item || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionOkOrElse {
                item_offset,
                item_size: layouts.get(item).size,
                res_payload_offset,
            })
        }
        "zip" if args.len() == 2 => {
            let VmLayoutKind::Option {
                item: left_item,
                item_offset: left_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option {
                item: right_item,
                item_offset: right_offset,
            } = layouts.get(args[1].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option {
                item: dst_tuple,
                item_offset: dst_item_offset,
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Tuple { fields, .. } = &layouts.get(dst_tuple).kind else {
                return None;
            };
            if fields.len() != 2
                || fields[0].layout_id != left_item
                || fields[1].layout_id != right_item
            {
                return None;
            }
            Some(OptionResultPlan::OptionZip {
                left_offset,
                left_size: layouts.get(left_item).size,
                right_offset,
                right_size: layouts.get(right_item).size,
                dst_item_offset,
                dst_field0_offset: fields[0].offset,
                dst_field1_offset: fields[1].offset,
            })
        }
        "is_some_and" if args.len() == 2 => {
            let VmLayoutKind::Option {
                item: src_item,
                item_offset: src_item_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionIsSomeAnd {
                src_item,
                src_item_offset,
            })
        }
        "take" if args.len() == 1 => {
            let VmLayoutKind::VmRef {
                mutable: true,
                inner,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option { item, item_offset } = layouts.get(inner).kind else {
                return None;
            };
            if inner != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::OptionTake {
                inner,
                item_offset,
                item_size: layouts.get(item).size,
                fallback_import,
            })
        }
        "replace" if args.len() == 2 => {
            let VmLayoutKind::VmRef {
                mutable: true,
                inner,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option { item, item_offset } = layouts.get(inner).kind else {
                return None;
            };
            if inner != dst.layout_id || args[1].layout_id != item {
                return None;
            }
            Some(OptionResultPlan::OptionReplace {
                inner,
                item_offset,
                item_size: layouts.get(item).size,
                fallback_import,
            })
        }
        "or" if args.len() == 2
            && args[0].layout_id == dst.layout_id
            && args[1].layout_id == dst.layout_id
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Option { .. }) =>
        {
            Some(OptionResultPlan::OptionOr)
        }
        "xor"
            if args.len() == 2
                && args[0].layout_id == dst.layout_id
                && args[1].layout_id == dst.layout_id
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Option { .. }) =>
        {
            Some(OptionResultPlan::OptionXor)
        }
        "map" if args.len() == 2 => {
            let VmLayoutKind::Option {
                item: src_item,
                item_offset: src_item_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option {
                item_offset: dst_item_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable) {
                return None;
            }
            Some(OptionResultPlan::OptionMap {
                src_item,
                src_item_offset,
                dst_item_offset,
            })
        }
        "map_or" if args.len() == 3 => {
            let VmLayoutKind::Option {
                item: src_item,
                item_offset: src_item_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if args[1].layout_id != dst.layout_id
                || !matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionMapOr {
                src_item,
                src_item_offset,
            })
        }
        "map_or_else" if args.len() == 3 => {
            let VmLayoutKind::Option {
                item: src_item,
                item_offset: src_item_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
                || !matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionMapOrElse {
                src_item,
                src_item_offset,
            })
        }
        "and_then" if args.len() == 2 => {
            let VmLayoutKind::Option {
                item: src_item,
                item_offset: src_item_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Option { .. })
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::OptionAndThen {
                src_item,
                src_item_offset,
            })
        }
        "or_else"
            if args.len() == 2
                && args[0].layout_id == dst.layout_id
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Option { .. })
                && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable) =>
        {
            Some(OptionResultPlan::OptionOrElse)
        }
        "filter" if args.len() == 2 && args[0].layout_id == dst.layout_id => {
            let VmLayoutKind::Option { item_offset, .. } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable) {
                return None;
            }
            Some(OptionResultPlan::OptionFilter { item_offset })
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    pub(super) fn exec_option_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: OptionResultPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            OptionResultPlan::OptionDefault => {
                unsafe {
                    *dst_ptr = 0u8;
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            OptionResultPlan::OptionIsSome { fallback_import }
            | OptionResultPlan::OptionIsNone { fallback_import } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let is_some = unsafe { *target } == 1;
                let res = if matches!(plan, OptionResultPlan::OptionIsSome { .. }) {
                    is_some
                } else {
                    !is_some
                };
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), res) };
                Ok(())
            }
            OptionResultPlan::OptionUnwrap {
                item_offset,
                item_size,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr,
                                item_size as usize,
                            );
                        }
                    }
                    unsafe { self.mark_slot_init(base, dst) };
                    Ok(())
                } else {
                    Err(BytecodeError::new("called `unwrap` on `None`", span))
                }
            }
            OptionResultPlan::OptionExpect {
                item_offset,
                item_size,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    self.drop_str_ref_slot(base, args[1]);
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr,
                                item_size as usize,
                            );
                        }
                    }
                    unsafe { self.mark_slot_init(base, dst) };
                    Ok(())
                } else {
                    let msg_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    let msg = unsafe { msg_ref.as_str() }.to_owned();
                    self.drop_str_ref_slot(base, args[1]);
                    Err(BytecodeError::new(msg, span))
                }
            }
            OptionResultPlan::OptionUnwrapOr {
                item_offset,
                item_size,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr,
                                item_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionUnwrapOrElse {
                item_offset,
                item_size,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    if item_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr,
                                item_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let res = unsafe { self.call_callable_raw(fn_ptr, &[], dst_ptr, span) };
                    self.exec_drop_register(base, args[1]);
                    res?;
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionOkOr {
                item_offset,
                item_size,
                res_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 0u32);
                        if item_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr.add(res_payload_offset as usize),
                                item_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 1u32);
                        self.move_reg_into(base, args[1], dst_ptr.add(res_payload_offset as usize));
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionOkOrElse {
                item_offset,
                item_size,
                res_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 0u32);
                        if item_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(item_offset as usize),
                                dst_ptr.add(res_payload_offset as usize),
                                item_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(
                            fn_ptr,
                            &[],
                            dst_ptr.add(res_payload_offset as usize),
                            span,
                        )
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                    unsafe { ptr::write(dst_ptr.cast::<u32>(), 1u32) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionZip {
                left_offset,
                left_size,
                right_offset,
                right_size,
                dst_item_offset,
                dst_field0_offset,
                dst_field1_offset,
            } => {
                let src0_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let src1_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let tag0 = unsafe { *src0_ptr };
                let tag1 = unsafe { *src1_ptr };
                if tag0 == 1 && tag1 == 1 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        clear_slot_bits(base, args[1]);
                        *dst_ptr = 1u8;
                        let tuple_ptr = dst_ptr.add(dst_item_offset as usize);
                        if left_size > 0 {
                            ptr::copy_nonoverlapping(
                                src0_ptr.add(left_offset as usize),
                                tuple_ptr.add(dst_field0_offset as usize),
                                left_size as usize,
                            );
                        }
                        if right_size > 0 {
                            ptr::copy_nonoverlapping(
                                src1_ptr.add(right_offset as usize),
                                tuple_ptr.add(dst_field1_offset as usize),
                                right_size as usize,
                            );
                        }
                    }
                } else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionIsSomeAnd {
                src_item,
                src_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let item_ptr = unsafe { src_ptr.add(src_item_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(item_ptr, src_item)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                }
                Ok(())
            }
            OptionResultPlan::OptionTake {
                inner,
                item_offset,
                item_size,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                }
                if let Some(h) = unsafe { vm_ref.stack_header() }
                    && !unsafe { BorrowHeader::can_overwrite(h) }
                {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                if unsafe { raw_ops::has_active_dynamic_borrows(target, inner, self.layouts()) } {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                let tag = unsafe { *target };
                unsafe {
                    *dst_ptr = tag;
                    if tag == 1 {
                        if item_size > 0 {
                            ptr::copy_nonoverlapping(
                                target.add(item_offset as usize),
                                dst_ptr.add(item_offset as usize),
                                item_size as usize,
                            );
                        }
                        *target = 0;
                    }
                }
                self.exec_drop_register(base, args[0]);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionReplace {
                inner,
                item_offset,
                item_size,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                }
                if let Some(h) = unsafe { vm_ref.stack_header() }
                    && !unsafe { BorrowHeader::can_overwrite(h) }
                {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                if unsafe { raw_ops::has_active_dynamic_borrows(target, inner, self.layouts()) } {
                    return Err(BytecodeError::new(
                        "cannot replace a value while part of it is referenced",
                        span,
                    ));
                }
                let val_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let target_depth = unsafe { vm_ref.frame_depth() };
                unsafe {
                    raw_ops::check_no_ref_escape(
                        val_ptr,
                        args[1].layout_id,
                        target_depth,
                        self.layouts(),
                    )
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                }
                let old_tag = unsafe { *target };
                unsafe {
                    *dst_ptr = old_tag;
                    if old_tag == 1 && item_size > 0 {
                        ptr::copy_nonoverlapping(
                            target.add(item_offset as usize),
                            dst_ptr.add(item_offset as usize),
                            item_size as usize,
                        );
                    }
                    self.move_reg_into(base, args[1], target.add(item_offset as usize));
                    *target = 1;
                }
                self.exec_drop_register(base, args[0]);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionOr => {
                let tag0 = unsafe { *base.add(args[0].byte_offset as usize) };
                if tag0 == 1 {
                    unsafe { self.move_reg_into(base, args[0], dst_ptr) };
                    self.exec_drop_register(base, args[1]);
                } else {
                    unsafe { clear_slot_bits(base, args[0]) };
                    unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionXor => {
                let tag0 = unsafe { *base.add(args[0].byte_offset as usize) };
                let tag1 = unsafe { *base.add(args[1].byte_offset as usize) };
                match (tag0 == 1, tag1 == 1) {
                    (true, false) => {
                        unsafe { self.move_reg_into(base, args[0], dst_ptr) };
                        unsafe { clear_slot_bits(base, args[1]) };
                    }
                    (false, true) => {
                        unsafe { clear_slot_bits(base, args[0]) };
                        unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                    }
                    (true, true) => {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        unsafe { *dst_ptr = 0u8 };
                    }
                    (false, false) => {
                        unsafe { clear_slot_bits(base, args[0]) };
                        unsafe { clear_slot_bits(base, args[1]) };
                        unsafe { *dst_ptr = 0u8 };
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionMap {
                src_item,
                src_item_offset,
                dst_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let item_ptr = unsafe { src_ptr.add(src_item_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(
                            fn_ptr,
                            &[(item_ptr, src_item)],
                            dst_ptr.add(dst_item_offset as usize),
                            span,
                        )
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                    unsafe { *dst_ptr = 1u8 };
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionMapOr {
                src_item,
                src_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                    let item_ptr = unsafe { src_ptr.add(src_item_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(item_ptr, src_item)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    self.exec_drop_register(base, args[2]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[2]);
                    unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionMapOrElse {
                src_item,
                src_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                let res = if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                    let item_ptr = unsafe { src_ptr.add(src_item_offset as usize) };
                    unsafe {
                        self.call_callable_raw(fn_ptr, &[(item_ptr, src_item)], dst_ptr, span)
                    }
                } else {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    unsafe { self.call_callable_raw(fn_ptr, &[], dst_ptr, span) }
                };
                self.exec_drop_register(base, args[1]);
                self.exec_drop_register(base, args[2]);
                res?;
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionAndThen {
                src_item,
                src_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let item_ptr = unsafe { src_ptr.add(src_item_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(item_ptr, src_item)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionOrElse => {
                let tag = unsafe { *base.add(args[0].byte_offset as usize) };
                if tag == 1 {
                    unsafe { self.move_reg_into(base, args[0], dst_ptr) };
                    self.exec_drop_register(base, args[1]);
                } else {
                    unsafe { clear_slot_bits(base, args[0]) };
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let res = unsafe { self.call_callable_raw(fn_ptr, &[], dst_ptr, span) };
                    self.exec_drop_register(base, args[1]);
                    res?;
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::OptionFilter { item_offset } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { *src_ptr };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let callable = unsafe { &*fn_ptr.cast::<VmCallable>() };
                    let callee_plan = &self.linked.frame_plans[callable.0.function];
                    let bound_count = usize::from(callable.0.bound_receiver.is_some());
                    let param_layout = callee_plan
                        .local_slots
                        .get(callee_plan.capture_count + bound_count)
                        .map(|s| s.layout_id)
                        .ok_or_else(|| {
                            BytecodeError::new("filter predicate expects one argument", span)
                        })?;
                    let cur_depth = self.frame().depth;
                    let header = BorrowHeader::with_coarse(cur_depth, 0, true);
                    let item_ptr = unsafe { src_ptr.add(item_offset as usize) };
                    let vm_ref = unsafe {
                        VmRef::new_stack(
                            ptr::NonNull::new_unchecked(item_ptr),
                            &header as *const BorrowHeader,
                            false,
                        )
                    }
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                    let mut keep = false;
                    let res = unsafe {
                        self.call_callable_raw(
                            fn_ptr,
                            &[((&vm_ref as *const VmRef).cast::<u8>(), param_layout)],
                            (&mut keep as *mut bool).cast::<u8>(),
                            span,
                        )
                    };
                    self.exec_drop_register(base, args[1]);
                    if let Err(err) = res {
                        self.exec_drop_register(base, args[0]);
                        return Err(err);
                    }
                    if keep {
                        unsafe { self.move_reg_into(base, args[0], dst_ptr) };
                    } else {
                        self.exec_drop_register(base, args[0]);
                        unsafe { *dst_ptr = 0u8 };
                    }
                } else {
                    unsafe { clear_slot_bits(base, args[0]) };
                    self.exec_drop_register(base, args[1]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }

            // --- Result<T, E> ---
            _ => unreachable!("non-Option plan routed to exec_option_raw"),
        }
    }
}
