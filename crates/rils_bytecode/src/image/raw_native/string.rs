//! Tier 1 zero-boxing raw stubs for built-in `String` methods.

use std::ptr;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, raw_ops, vm_op::SlotRef,
};

#[derive(Clone, Copy)]
pub(in crate::image) enum StringPlan {
    Default,
    Add,
    Len {
        fallback_import: u32,
    },
    IsEmpty {
        fallback_import: u32,
    },
    Clone {
        fallback_import: u32,
    },
    Eq {
        fallback_import: u32,
    },
    Contains {
        fallback_import: u32,
    },
    StartsWith {
        fallback_import: u32,
    },
    EndsWith {
        fallback_import: u32,
    },
    Find {
        item_offset: u32,
        fallback_import: u32,
    },
    Rfind {
        item_offset: u32,
        fallback_import: u32,
    },
    Trim {
        fallback_import: u32,
    },
    TrimStart {
        fallback_import: u32,
    },
    TrimEnd {
        fallback_import: u32,
    },
    ToLowercase {
        fallback_import: u32,
    },
    ToUppercase {
        fallback_import: u32,
    },
    Replace {
        fallback_import: u32,
    },
    Repeat {
        fallback_import: u32,
    },
    StripPrefix {
        item_offset: u32,
        fallback_import: u32,
    },
    StripSuffix {
        item_offset: u32,
        fallback_import: u32,
    },
}

fn is_ref_to_string(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(
        layouts.get(slot.layout_id).kind,
        VmLayoutKind::VmRef { inner, .. }
            if matches!(layouts.get(inner).kind, VmLayoutKind::String)
    )
}

fn is_string(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::String)
}

pub(in crate::image) fn link_string(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<StringPlan> {
    let is_string_owner = matches!(owner_name, "String" | "string");
    if !is_string_owner {
        // Also handle trait-path symbols (`Default::default`, `Clone::clone`, `PartialEq::eq`, `Add::add`)
        // when the call site is specialized to `String` slots.
        return match (owner_name, member_name) {
            ("Default", "default") if args.is_empty() && is_string(dst, layouts) => {
                Some(StringPlan::Default)
            }
            ("Add", "add")
                if args.len() == 2
                    && is_string(args[0], layouts)
                    && is_string(args[1], layouts)
                    && is_string(dst, layouts) =>
            {
                Some(StringPlan::Add)
            }
            ("Clone", "clone")
                if args.len() == 1
                    && is_ref_to_string(args[0], layouts)
                    && is_string(dst, layouts) =>
            {
                Some(StringPlan::Clone { fallback_import })
            }
            ("PartialEq", "eq")
                if args.len() == 2
                    && is_ref_to_string(args[0], layouts)
                    && is_ref_to_string(args[1], layouts)
                    && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
            {
                Some(StringPlan::Eq { fallback_import })
            }
            _ => None,
        };
    }
    match member_name {
        "default" if args.is_empty() && is_string(dst, layouts) => Some(StringPlan::Default),
        "add"
            if args.len() == 2
                && is_string(args[0], layouts)
                && is_string(args[1], layouts)
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::Add)
        }
        "len"
            if args.len() == 1
                && is_ref_to_string(args[0], layouts)
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(StringPlan::Len { fallback_import })
        }
        "is_empty"
            if args.len() == 1
                && is_ref_to_string(args[0], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::IsEmpty { fallback_import })
        }
        "clone"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::Clone { fallback_import })
        }
        "eq" if args.len() == 2
            && is_ref_to_string(args[0], layouts)
            && is_ref_to_string(args[1], layouts)
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::Eq { fallback_import })
        }
        "contains"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::Contains { fallback_import })
        }
        "starts_with"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::StartsWith { fallback_import })
        }
        "ends_with"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts)
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::EndsWith { fallback_import })
        }
        "find" | "rfind"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts) =>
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
                Some(StringPlan::Find {
                    item_offset,
                    fallback_import,
                })
            } else {
                Some(StringPlan::Rfind {
                    item_offset,
                    fallback_import,
                })
            }
        }
        "trim"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::Trim { fallback_import })
        }
        "trim_start"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::TrimStart { fallback_import })
        }
        "trim_end"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::TrimEnd { fallback_import })
        }
        "to_lowercase"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::ToLowercase { fallback_import })
        }
        "to_uppercase"
            if args.len() == 1 && is_ref_to_string(args[0], layouts) && is_string(dst, layouts) =>
        {
            Some(StringPlan::ToUppercase { fallback_import })
        }
        "replace"
            if args.len() == 3
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts)
                && is_string(args[2], layouts)
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::Replace { fallback_import })
        }
        "repeat"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::Repeat { fallback_import })
        }
        "strip_prefix" | "strip_suffix"
            if args.len() == 2
                && is_ref_to_string(args[0], layouts)
                && is_string(args[1], layouts) =>
        {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(item).kind, VmLayoutKind::String) {
                return None;
            }
            if member_name == "strip_prefix" {
                Some(StringPlan::StripPrefix {
                    item_offset,
                    fallback_import,
                })
            } else {
                Some(StringPlan::StripSuffix {
                    item_offset,
                    fallback_import,
                })
            }
        }
        _ => None,
    }
}

#[inline]
unsafe fn take_string_reg(base: *mut u8, slot: SlotRef) -> String {
    let s = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<String>()) };
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len)
        };
    }
    s
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_string_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: StringPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            StringPlan::Default => {
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), String::new());
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Add => {
                let mut a = unsafe { take_string_reg(base, args[0]) };
                let b = unsafe { &*base.add(args[1].byte_offset as usize).cast::<String>() };
                a.push_str(b);
                self.exec_drop_register(base, args[1]);
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), a);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Len { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let len = unsafe { &*s_ptr.cast::<String>() }.len();
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            StringPlan::IsEmpty { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let empty = unsafe { &*s_ptr.cast::<String>() }.is_empty();
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            StringPlan::Clone { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let cloned = unsafe { &*s_ptr.cast::<String>() }.clone();
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), cloned);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Eq { fallback_import } => {
                let (Some((_, a_ptr)), Some((_, b_ptr))) = (
                    self.deref_direct_ref(base, args[0]),
                    self.deref_direct_ref(base, args[1]),
                ) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let eq = unsafe { *a_ptr.cast::<String>() == *b_ptr.cast::<String>() };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), eq) };
                Ok(())
            }
            StringPlan::Contains { fallback_import }
            | StringPlan::StartsWith { fallback_import }
            | StringPlan::EndsWith { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let pat = unsafe { &*base.add(args[1].byte_offset as usize).cast::<String>() };
                let res = match plan {
                    StringPlan::Contains { .. } => s.contains(pat.as_str()),
                    StringPlan::StartsWith { .. } => s.starts_with(pat.as_str()),
                    StringPlan::EndsWith { .. } => s.ends_with(pat.as_str()),
                    _ => unreachable!(),
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), res) };
                Ok(())
            }
            StringPlan::Find {
                item_offset,
                fallback_import,
            }
            | StringPlan::Rfind {
                item_offset,
                fallback_import,
            } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let pat = unsafe { &*base.add(args[1].byte_offset as usize).cast::<String>() };
                let found = if matches!(plan, StringPlan::Find { .. }) {
                    s.find(pat.as_str())
                } else {
                    s.rfind(pat.as_str())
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
            StringPlan::Trim { fallback_import }
            | StringPlan::TrimStart { fallback_import }
            | StringPlan::TrimEnd { fallback_import }
            | StringPlan::ToLowercase { fallback_import }
            | StringPlan::ToUppercase { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let out = match plan {
                    StringPlan::Trim { .. } => s.trim().to_owned(),
                    StringPlan::TrimStart { .. } => s.trim_start().to_owned(),
                    StringPlan::TrimEnd { .. } => s.trim_end().to_owned(),
                    StringPlan::ToLowercase { .. } => s.to_lowercase(),
                    StringPlan::ToUppercase { .. } => s.to_uppercase(),
                    _ => unreachable!(),
                };
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Replace { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let from = unsafe { &*base.add(args[1].byte_offset as usize).cast::<String>() };
                let to = unsafe { &*base.add(args[2].byte_offset as usize).cast::<String>() };
                let out = s.replace(from.as_str(), to.as_str());
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                self.exec_drop_register(base, args[2]);
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Repeat { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let count =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let out = s.repeat(count);
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<String>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::StripPrefix {
                item_offset,
                fallback_import,
            }
            | StringPlan::StripSuffix {
                item_offset,
                fallback_import,
            } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<String>() };
                let pat = unsafe { &*base.add(args[1].byte_offset as usize).cast::<String>() };
                let stripped = if matches!(plan, StringPlan::StripPrefix { .. }) {
                    s.strip_prefix(pat.as_str()).map(str::to_owned)
                } else {
                    s.strip_suffix(pat.as_str()).map(str::to_owned)
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                match stripped {
                    Some(v) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<String>(), v);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
        }
    }
}
