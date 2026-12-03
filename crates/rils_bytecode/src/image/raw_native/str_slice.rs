//! Tier 1 zero-boxing raw stubs for built-in `str` (`&str` / `VmStrRef`) methods.

use std::ptr;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString, borrow::VmStrRef,
    vm_op::SlotRef,
};

#[derive(Clone, Copy)]
pub(in crate::image) enum StrSlicePlan {
    Len,
    IsEmpty,
    Eq,
    Clone,
    Contains,
    StartsWith,
    EndsWith,
    Find {
        item_offset: u32,
    },
    Rfind {
        item_offset: u32,
    },
    Trim,
    TrimStart,
    TrimEnd,
    StripPrefix {
        item_offset: u32,
    },
    StripSuffix {
        item_offset: u32,
    },
    SplitOnce {
        item_offset: u32,
        left_offset: u32,
        right_offset: u32,
    },
    GetRange {
        item_offset: u32,
    },
    ToString,
    ToLowercase,
    ToUppercase,
    Replace,
    Repeat,
}

#[inline]
fn is_str_ref(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::StrRef)
}

#[inline]
fn is_string(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::String)
}

pub(in crate::image) fn link_str_slice(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
) -> Option<StrSlicePlan> {
    if !matches!(owner_name, "str" | "Str") {
        return match (owner_name, member_name) {
            ("PartialEq", "eq")
                if args.len() == 2
                    && is_str_ref(args[0], layouts)
                    && is_str_ref(args[1], layouts)
                    && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
            {
                Some(StrSlicePlan::Eq)
            }
            ("Clone", "clone")
                if args.len() == 1 && is_str_ref(args[0], layouts) && is_str_ref(dst, layouts) =>
            {
                Some(StrSlicePlan::Clone)
            }
            _ => None,
        };
    }

    match member_name {
        "len"
            if args.len() == 1
                && is_str_ref(args[0], layouts)
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(StrSlicePlan::Len)
        }
        "is_empty"
            if args.len() == 1
                && is_str_ref(args[0], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StrSlicePlan::IsEmpty)
        }
        "eq" if args.len() == 2
            && is_str_ref(args[0], layouts)
            && is_str_ref(args[1], layouts)
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StrSlicePlan::Eq)
        }
        "contains"
            if args.len() == 2
                && is_str_ref(args[0], layouts)
                && is_str_ref(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StrSlicePlan::Contains)
        }
        "starts_with"
            if args.len() == 2
                && is_str_ref(args[0], layouts)
                && is_str_ref(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StrSlicePlan::StartsWith)
        }
        "ends_with"
            if args.len() == 2
                && is_str_ref(args[0], layouts)
                && is_str_ref(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StrSlicePlan::EndsWith)
        }
        "find" | "rfind"
            if args.len() == 2 && is_str_ref(args[0], layouts) && is_str_ref(args[1], layouts) =>
        {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(
                layouts.get(item).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            ) {
                return None;
            }
            if member_name == "find" {
                Some(StrSlicePlan::Find { item_offset })
            } else {
                Some(StrSlicePlan::Rfind { item_offset })
            }
        }
        "trim" if args.len() == 1 && is_str_ref(args[0], layouts) && is_str_ref(dst, layouts) => {
            Some(StrSlicePlan::Trim)
        }
        "trim_start"
            if args.len() == 1 && is_str_ref(args[0], layouts) && is_str_ref(dst, layouts) =>
        {
            Some(StrSlicePlan::TrimStart)
        }
        "trim_end"
            if args.len() == 1 && is_str_ref(args[0], layouts) && is_str_ref(dst, layouts) =>
        {
            Some(StrSlicePlan::TrimEnd)
        }
        "strip_prefix" | "strip_suffix"
            if args.len() == 2 && is_str_ref(args[0], layouts) && is_str_ref(args[1], layouts) =>
        {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(item).kind, VmLayoutKind::StrRef) {
                return None;
            }
            if member_name == "strip_prefix" {
                Some(StrSlicePlan::StripPrefix { item_offset })
            } else {
                Some(StrSlicePlan::StripSuffix { item_offset })
            }
        }
        "split_once"
            if args.len() == 2 && is_str_ref(args[0], layouts) && is_str_ref(args[1], layouts) =>
        {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            let VmLayoutKind::Tuple { fields, .. } = &layouts.get(item).kind else {
                return None;
            };
            if fields.len() != 2
                || !matches!(layouts.get(fields[0].layout_id).kind, VmLayoutKind::StrRef)
                || !matches!(layouts.get(fields[1].layout_id).kind, VmLayoutKind::StrRef)
            {
                return None;
            }
            Some(StrSlicePlan::SplitOnce {
                item_offset,
                left_offset: fields[0].offset,
                right_offset: fields[1].offset,
            })
        }
        "get"
            if args.len() == 2
                && is_str_ref(args[0], layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::RustLeaf | VmLayoutKind::Opaque
                ) =>
        {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(item).kind, VmLayoutKind::StrRef) {
                return None;
            }
            Some(StrSlicePlan::GetRange { item_offset })
        }
        "to_string"
            if args.len() == 1 && is_str_ref(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StrSlicePlan::ToString)
        }
        "to_lowercase"
            if args.len() == 1 && is_str_ref(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StrSlicePlan::ToLowercase)
        }
        "to_uppercase"
            if args.len() == 1 && is_str_ref(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StrSlicePlan::ToUppercase)
        }
        "replace"
            if args.len() == 3
                && is_str_ref(args[0], layouts)
                && is_str_ref(args[1], layouts)
                && is_str_ref(args[2], layouts)
                && is_string(dst, layouts) =>
        {
            Some(StrSlicePlan::Replace)
        }
        "repeat"
            if args.len() == 2
                && is_str_ref(args[0], layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && is_string(dst, layouts) =>
        {
            Some(StrSlicePlan::Repeat)
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_str_slice_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: StrSlicePlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let read_str_ref =
            |slot: SlotRef| -> VmStrRef { unsafe { *base.add(slot.byte_offset as usize).cast() } };

        match plan {
            StrSlicePlan::Len => {
                let s = read_str_ref(args[0]);
                let len = s.len;
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            StrSlicePlan::IsEmpty => {
                let s = read_str_ref(args[0]);
                let empty = s.len == 0;
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            StrSlicePlan::Eq => {
                let a = read_str_ref(args[0]);
                let b = read_str_ref(args[1]);
                let eq = unsafe { a.as_str() == b.as_str() };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), eq) };
                Ok(())
            }
            StrSlicePlan::Clone => {
                let a = read_str_ref(args[0]);
                let cloned = unsafe { a.clone_ref() }.map_err(|m| BytecodeError::new(m, span))?;
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmStrRef>(), cloned);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StrSlicePlan::Contains | StrSlicePlan::StartsWith | StrSlicePlan::EndsWith => {
                let s = read_str_ref(args[0]);
                let pat = read_str_ref(args[1]);
                let text = unsafe { s.as_str() };
                let pat_text = unsafe { pat.as_str() };
                let res = match plan {
                    StrSlicePlan::Contains => text.contains(pat_text),
                    StrSlicePlan::StartsWith => text.starts_with(pat_text),
                    StrSlicePlan::EndsWith => text.ends_with(pat_text),
                    _ => unreachable!(),
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), res) };
                Ok(())
            }
            StrSlicePlan::Find { item_offset } | StrSlicePlan::Rfind { item_offset } => {
                let s = read_str_ref(args[0]);
                let pat = read_str_ref(args[1]);
                let found = if matches!(plan, StrSlicePlan::Find { .. }) {
                    unsafe { s.as_str().find(pat.as_str()) }
                } else {
                    unsafe { s.as_str().rfind(pat.as_str()) }
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match found {
                    Some(idx) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<usize>(), idx);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            StrSlicePlan::Trim | StrSlicePlan::TrimStart | StrSlicePlan::TrimEnd => {
                let s = read_str_ref(args[0]);
                let text = unsafe { s.as_str() };
                let trimmed = match plan {
                    StrSlicePlan::Trim => text.trim(),
                    StrSlicePlan::TrimStart => text.trim_start(),
                    StrSlicePlan::TrimEnd => text.trim_end(),
                    _ => unreachable!(),
                };
                let start = if trimmed.is_empty() {
                    0
                } else {
                    (trimmed.as_ptr() as usize) - (text.as_ptr() as usize)
                };
                let end = start + trimmed.len();
                let out =
                    unsafe { s.subslice(start, end) }.map_err(|m| BytecodeError::new(m, span))?;
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmStrRef>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StrSlicePlan::StripPrefix { item_offset } => {
                let s = read_str_ref(args[0]);
                let pat = read_str_ref(args[1]);
                let text = unsafe { s.as_str() };
                let pat_text = unsafe { pat.as_str() };
                let out = if text.starts_with(pat_text) {
                    Some(
                        unsafe { s.subslice(pat_text.len(), text.len()) }
                            .map_err(|m| BytecodeError::new(m, span))?,
                    )
                } else {
                    None
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match out {
                    Some(sub) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<VmStrRef>(), sub);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            StrSlicePlan::StripSuffix { item_offset } => {
                let s = read_str_ref(args[0]);
                let pat = read_str_ref(args[1]);
                let text = unsafe { s.as_str() };
                let pat_text = unsafe { pat.as_str() };
                let out = if text.ends_with(pat_text) {
                    Some(
                        unsafe { s.subslice(0, text.len() - pat_text.len()) }
                            .map_err(|m| BytecodeError::new(m, span))?,
                    )
                } else {
                    None
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match out {
                    Some(sub) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<VmStrRef>(), sub);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            StrSlicePlan::SplitOnce {
                item_offset,
                left_offset,
                right_offset,
            } => {
                let s = read_str_ref(args[0]);
                let pat = read_str_ref(args[1]);
                let text = unsafe { s.as_str() };
                let pat_text = unsafe { pat.as_str() };
                let found = if let Some(idx) = text.find(pat_text) {
                    let left =
                        unsafe { s.subslice(0, idx) }.map_err(|m| BytecodeError::new(m, span))?;
                    let right = match unsafe { s.subslice(idx + pat_text.len(), text.len()) } {
                        Ok(r) => r,
                        Err(m) => {
                            unsafe { left.drop_ref() };
                            return Err(BytecodeError::new(m, span));
                        }
                    };
                    Some((left, right))
                } else {
                    None
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match found {
                    Some((left, right)) => unsafe {
                        *dst_ptr = 1u8;
                        let tuple_ptr = dst_ptr.add(item_offset as usize);
                        ptr::write(tuple_ptr.add(left_offset as usize).cast::<VmStrRef>(), left);
                        ptr::write(
                            tuple_ptr.add(right_offset as usize).cast::<VmStrRef>(),
                            right,
                        );
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            StrSlicePlan::GetRange { item_offset } => {
                let s = read_str_ref(args[0]);
                let text = unsafe { s.as_str() };
                let range_val = unsafe {
                    &*base
                        .add(args[1].byte_offset as usize)
                        .cast::<rils_execution::value::Value>()
                };
                let (start, end) = crate::runtime_builtins::read_native(range_val, |read| {
                    read.with_rust::<rils_stdlib::stdlib::range::Range<usize>, _>(
                        rils_stdlib::stdlib::range::Range::bounds,
                    )
                })
                .map_err(|m| BytecodeError::new(m, span))?;
                let out = if start <= end
                    && end <= text.len()
                    && text.is_char_boundary(start)
                    && text.is_char_boundary(end)
                {
                    Some(
                        unsafe { s.subslice(start, end) }
                            .map_err(|m| BytecodeError::new(m, span))?,
                    )
                } else {
                    None
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match out {
                    Some(sub) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<VmStrRef>(), sub);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            StrSlicePlan::ToString | StrSlicePlan::ToLowercase | StrSlicePlan::ToUppercase => {
                let s = read_str_ref(args[0]);
                let text = unsafe { s.as_str() };
                let out = match plan {
                    StrSlicePlan::ToString => VmString::from_str(text),
                    StrSlicePlan::ToLowercase => VmString::from_lowercase(text),
                    StrSlicePlan::ToUppercase => VmString::from_uppercase(text),
                    _ => unreachable!(),
                };
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StrSlicePlan::Replace => {
                let s = read_str_ref(args[0]);
                let from = read_str_ref(args[1]);
                let to = read_str_ref(args[2]);
                let out =
                    VmString::from_owned(unsafe { s.as_str().replace(from.as_str(), to.as_str()) });
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                self.exec_drop_register(base, args[2]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StrSlicePlan::Repeat => {
                let s = read_str_ref(args[0]);
                let count =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let out = VmString::repeat_str(unsafe { s.as_str() }, count);
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
        }
    }
}
