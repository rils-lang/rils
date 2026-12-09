//! Link-time raw plans and execution for `Result<T, E>`.

use std::ptr;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, borrow::VmStrRef,
    vm_op::SlotRef,
};

use super::{OptionResultPlan, clear_slot_bits};

pub(super) fn link_result(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<OptionResultPlan> {
    match member_name {
        "is_ok" | "is_err" if args.len() == 1 => {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(inner).kind, VmLayoutKind::Result { .. })
                || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
            {
                return None;
            }
            if member_name == "is_ok" {
                Some(OptionResultPlan::ResultIsOk { fallback_import })
            } else {
                Some(OptionResultPlan::ResultIsErr { fallback_import })
            }
        }
        "ok" if args.len() == 1 => {
            let VmLayoutKind::Result {
                ok,
                payload_offset: res_payload_offset,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option {
                item,
                item_offset: opt_item_offset,
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if ok != item {
                return None;
            }
            Some(OptionResultPlan::ResultOk {
                res_payload_offset,
                ok_size: layouts.get(ok).size,
                opt_item_offset,
            })
        }
        "err" if args.len() == 1 => {
            let VmLayoutKind::Result {
                err,
                payload_offset: res_payload_offset,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Option {
                item,
                item_offset: opt_item_offset,
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if err != item {
                return None;
            }
            Some(OptionResultPlan::ResultErr {
                res_payload_offset,
                err_size: layouts.get(err).size,
                opt_item_offset,
            })
        }
        "unwrap" if args.len() == 1 => {
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if ok != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::ResultUnwrap {
                payload_offset,
                ok_size: layouts.get(ok).size,
                err_layout: err,
            })
        }
        "expect" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if ok != dst.layout_id
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::StrRef)
            {
                return None;
            }
            Some(OptionResultPlan::ResultExpect {
                payload_offset,
                ok_size: layouts.get(ok).size,
                err_layout: err,
            })
        }
        "unwrap_err" if args.len() == 1 => {
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if err != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::ResultUnwrapErr {
                payload_offset,
                err_size: layouts.get(err).size,
                ok_layout: ok,
            })
        }
        "expect_err" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if err != dst.layout_id
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::StrRef)
            {
                return None;
            }
            Some(OptionResultPlan::ResultExpectErr {
                payload_offset,
                err_size: layouts.get(err).size,
                ok_layout: ok,
            })
        }
        "unwrap_or" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok, payload_offset, ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if ok != dst.layout_id || args[1].layout_id != dst.layout_id {
                return None;
            }
            Some(OptionResultPlan::ResultUnwrapOr {
                payload_offset,
                ok_size: layouts.get(ok).size,
            })
        }
        "unwrap_or_else" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok,
                err,
                payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if ok != dst.layout_id
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultUnwrapOrElse {
                payload_offset,
                ok_size: layouts.get(ok).size,
                err_layout: err,
            })
        }
        "is_ok_and" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                payload_offset: src_payload_offset,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultIsOkAnd {
                src_ok,
                src_payload_offset,
            })
        }
        "is_err_and" if args.len() == 2 => {
            let VmLayoutKind::Result {
                err: src_err,
                payload_offset: src_payload_offset,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultIsErrAnd {
                src_err,
                src_payload_offset,
            })
        }
        "map" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                err: src_err,
                payload_offset: src_payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                err: dst_err,
                payload_offset: dst_payload_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if src_err != dst_err
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultMap {
                src_ok,
                src_err_size: layouts.get(src_err).size,
                src_payload_offset,
                dst_payload_offset,
            })
        }
        "map_or" if args.len() == 3 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                payload_offset: src_payload_offset,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if args[1].layout_id != dst.layout_id
                || !matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultMapOr {
                src_ok,
                src_payload_offset,
            })
        }
        "map_or_else" if args.len() == 3 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                err: src_err,
                payload_offset: src_payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
                || !matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultMapOrElse {
                src_ok,
                src_err,
                src_payload_offset,
            })
        }
        "map_err" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                err: src_err,
                payload_offset: src_payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                ok: dst_ok,
                payload_offset: dst_payload_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if src_ok != dst_ok
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultMapErr {
                src_err,
                src_ok_size: layouts.get(src_ok).size,
                src_payload_offset,
                dst_payload_offset,
            })
        }
        "and_then" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                err: src_err,
                payload_offset: src_payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                err: dst_err,
                payload_offset: dst_payload_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if src_err != dst_err
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultAndThen {
                src_ok,
                src_err_size: layouts.get(src_err).size,
                src_payload_offset,
                dst_payload_offset,
            })
        }
        "or_else" if args.len() == 2 => {
            let VmLayoutKind::Result {
                ok: src_ok,
                err: src_err,
                payload_offset: src_payload_offset,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::Result {
                ok: dst_ok,
                payload_offset: dst_payload_offset,
                ..
            } = layouts.get(dst.layout_id).kind
            else {
                return None;
            };
            if src_ok != dst_ok
                || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
            {
                return None;
            }
            Some(OptionResultPlan::ResultOrElse {
                src_err,
                src_ok_size: layouts.get(src_ok).size,
                src_payload_offset,
                dst_payload_offset,
            })
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    pub(super) fn exec_result_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: OptionResultPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            OptionResultPlan::ResultIsOk { fallback_import }
            | OptionResultPlan::ResultIsErr { fallback_import } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let is_ok = unsafe { ptr::read(target.cast::<u32>()) } == 0;
                let res = if matches!(plan, OptionResultPlan::ResultIsOk { .. }) {
                    is_ok
                } else {
                    !is_ok
                };
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), res) };
                Ok(())
            }
            OptionResultPlan::ResultOk {
                res_payload_offset,
                ok_size,
                opt_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        *dst_ptr = 1u8;
                        if ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(res_payload_offset as usize),
                                dst_ptr.add(opt_item_offset as usize),
                                ok_size as usize,
                            );
                        }
                    }
                } else {
                    self.exec_drop_register(base, args[0]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultErr {
                res_payload_offset,
                err_size,
                opt_item_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 1 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        *dst_ptr = 1u8;
                        if err_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(res_payload_offset as usize),
                                dst_ptr.add(opt_item_offset as usize),
                                err_size as usize,
                            );
                        }
                    }
                } else {
                    self.exec_drop_register(base, args[0]);
                    unsafe { *dst_ptr = 0u8 };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultUnwrap {
                payload_offset,
                ok_size,
                err_layout,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        if ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                ok_size as usize,
                            );
                        }
                        self.mark_slot_init(base, dst);
                    }
                    Ok(())
                } else {
                    let formatted = self.format_raw_display(
                        unsafe { src_ptr.add(payload_offset as usize) },
                        err_layout,
                        span,
                    );
                    self.exec_drop_register(base, args[0]);
                    let text = formatted?;
                    Err(BytecodeError::new(
                        format!("called `unwrap` on Err({text})"),
                        span,
                    ))
                }
            }
            OptionResultPlan::ResultExpect {
                payload_offset,
                ok_size,
                err_layout,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe { clear_slot_bits(base, args[0]) };
                    self.drop_str_ref_slot(base, args[1]);
                    unsafe {
                        if ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                ok_size as usize,
                            );
                        }
                        self.mark_slot_init(base, dst);
                    }
                    Ok(())
                } else {
                    let formatted = self.format_raw_display(
                        unsafe { src_ptr.add(payload_offset as usize) },
                        err_layout,
                        span,
                    );
                    self.exec_drop_register(base, args[0]);
                    let msg_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    let msg = unsafe { msg_ref.as_str() }.to_owned();
                    self.drop_str_ref_slot(base, args[1]);
                    let text = formatted?;
                    Err(BytecodeError::new(format!("{msg}: {text}"), span))
                }
            }
            OptionResultPlan::ResultUnwrapErr {
                payload_offset,
                err_size,
                ok_layout,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 1 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        if err_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                err_size as usize,
                            );
                        }
                        self.mark_slot_init(base, dst);
                    }
                    Ok(())
                } else {
                    let formatted = self.format_raw_display(
                        unsafe { src_ptr.add(payload_offset as usize) },
                        ok_layout,
                        span,
                    );
                    self.exec_drop_register(base, args[0]);
                    let text = formatted?;
                    Err(BytecodeError::new(
                        format!("called `unwrap_err` on Ok({text})"),
                        span,
                    ))
                }
            }
            OptionResultPlan::ResultExpectErr {
                payload_offset,
                err_size,
                ok_layout,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 1 {
                    unsafe { clear_slot_bits(base, args[0]) };
                    self.drop_str_ref_slot(base, args[1]);
                    unsafe {
                        if err_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                err_size as usize,
                            );
                        }
                        self.mark_slot_init(base, dst);
                    }
                    Ok(())
                } else {
                    let formatted = self.format_raw_display(
                        unsafe { src_ptr.add(payload_offset as usize) },
                        ok_layout,
                        span,
                    );
                    self.exec_drop_register(base, args[0]);
                    let msg_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    let msg = unsafe { msg_ref.as_str() }.to_owned();
                    self.drop_str_ref_slot(base, args[1]);
                    let text = formatted?;
                    Err(BytecodeError::new(format!("{msg}: {text}"), span))
                }
            }
            OptionResultPlan::ResultUnwrapOr {
                payload_offset,
                ok_size,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe {
                        clear_slot_bits(base, args[0]);
                        if ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                ok_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    self.exec_drop_register(base, args[0]);
                    unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultUnwrapOrElse {
                payload_offset,
                ok_size,
                err_layout,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 0 {
                    if ok_size > 0 {
                        unsafe {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(payload_offset as usize),
                                dst_ptr,
                                ok_size as usize,
                            );
                        }
                    }
                    self.exec_drop_register(base, args[1]);
                } else {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let err_ptr = unsafe { src_ptr.add(payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(err_ptr, err_layout)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultIsOkAnd {
                src_ok,
                src_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe { clear_slot_bits(base, args[0]) };
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let ok_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(ok_ptr, src_ok)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                }
                Ok(())
            }
            OptionResultPlan::ResultIsErrAnd {
                src_err,
                src_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 1 {
                    unsafe { clear_slot_bits(base, args[0]) };
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let err_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(err_ptr, src_err)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                }
                Ok(())
            }
            OptionResultPlan::ResultMap {
                src_ok,
                src_err_size,
                src_payload_offset,
                dst_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 0 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let ok_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(
                            fn_ptr,
                            &[(ok_ptr, src_ok)],
                            dst_ptr.add(dst_payload_offset as usize),
                            span,
                        )
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                    unsafe { ptr::write(dst_ptr.cast::<u32>(), 0u32) };
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 1u32);
                        if src_err_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(src_payload_offset as usize),
                                dst_ptr.add(dst_payload_offset as usize),
                                src_err_size as usize,
                            );
                        }
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultMapOr {
                src_ok,
                src_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                if tag == 0 {
                    unsafe { clear_slot_bits(base, args[0]) };
                    let fn_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                    let ok_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(ok_ptr, src_ok)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    self.exec_drop_register(base, args[2]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[2]);
                    unsafe { self.move_reg_into(base, args[1], dst_ptr) };
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultMapOrElse {
                src_ok,
                src_err,
                src_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                let res = if tag == 0 {
                    let fn_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                    let ok_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    unsafe { self.call_callable_raw(fn_ptr, &[(ok_ptr, src_ok)], dst_ptr, span) }
                } else {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let err_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    unsafe { self.call_callable_raw(fn_ptr, &[(err_ptr, src_err)], dst_ptr, span) }
                };
                self.exec_drop_register(base, args[1]);
                self.exec_drop_register(base, args[2]);
                res?;
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultMapErr {
                src_err,
                src_ok_size,
                src_payload_offset,
                dst_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let err_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(
                            fn_ptr,
                            &[(err_ptr, src_err)],
                            dst_ptr.add(dst_payload_offset as usize),
                            span,
                        )
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                    unsafe { ptr::write(dst_ptr.cast::<u32>(), 1u32) };
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 0u32);
                        if src_ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(src_payload_offset as usize),
                                dst_ptr.add(dst_payload_offset as usize),
                                src_ok_size as usize,
                            );
                        }
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultAndThen {
                src_ok,
                src_err_size,
                src_payload_offset,
                dst_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 0 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let ok_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(ok_ptr, src_ok)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 1u32);
                        if src_err_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(src_payload_offset as usize),
                                dst_ptr.add(dst_payload_offset as usize),
                                src_err_size as usize,
                            );
                        }
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            OptionResultPlan::ResultOrElse {
                src_err,
                src_ok_size,
                src_payload_offset,
                dst_payload_offset,
            } => {
                let src_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                let tag = unsafe { ptr::read(src_ptr.cast::<u32>()) };
                unsafe { clear_slot_bits(base, args[0]) };
                if tag == 1 {
                    let fn_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                    let err_ptr = unsafe { src_ptr.add(src_payload_offset as usize) };
                    let res = unsafe {
                        self.call_callable_raw(fn_ptr, &[(err_ptr, src_err)], dst_ptr, span)
                    };
                    self.exec_drop_register(base, args[1]);
                    res?;
                } else {
                    self.exec_drop_register(base, args[1]);
                    unsafe {
                        ptr::write(dst_ptr.cast::<u32>(), 0u32);
                        if src_ok_size > 0 {
                            ptr::copy_nonoverlapping(
                                src_ptr.add(src_payload_offset as usize),
                                dst_ptr.add(dst_payload_offset as usize),
                                src_ok_size as usize,
                            );
                        }
                    }
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            _ => unreachable!("non-Result plan routed to exec_result_raw"),
        }
    }
}
