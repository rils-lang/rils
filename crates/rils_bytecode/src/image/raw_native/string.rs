//! Tier 1 zero-boxing raw stubs for built-in owned `string` (`String`) methods.

use std::ptr;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
    borrow::{BorrowHeader, VmStrRef},
    raw_ops,
    vm_op::SlotRef,
};

#[derive(Clone, Copy)]
pub(in crate::image) enum StringPlan {
    New,
    WithCapacity,
    FromStr,
    AddStr,
    AsStr {
        fallback_import: u32,
    },
    Capacity {
        fallback_import: u32,
    },
    Reserve {
        fallback_import: u32,
    },
    ShrinkToFit {
        fallback_import: u32,
    },
    Push {
        fallback_import: u32,
    },
    PushStr {
        fallback_import: u32,
    },
    Pop {
        item_offset: u32,
        fallback_import: u32,
    },
    Truncate {
        fallback_import: u32,
    },
    Insert {
        fallback_import: u32,
    },
    InsertStr {
        fallback_import: u32,
    },
    Remove {
        fallback_import: u32,
    },
    SplitOff {
        fallback_import: u32,
    },
    Clear {
        fallback_import: u32,
    },
    Clone {
        fallback_import: u32,
    },
    Eq {
        fallback_import: u32,
    },
}

fn is_ref_to_string(slot: SlotRef, require_mut: bool, layouts: &LayoutTable) -> bool {
    matches!(
        layouts.get(slot.layout_id).kind,
        VmLayoutKind::VmRef { mutable, inner }
            if (!require_mut || mutable) && matches!(layouts.get(inner).kind, VmLayoutKind::String)
    )
}

fn is_string(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::String)
}

fn is_str_ref(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::StrRef)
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
        return match (owner_name, member_name) {
            ("Default", "default") if args.is_empty() && is_string(dst, layouts) => {
                Some(StringPlan::New)
            }
            ("Add", "add")
                if args.len() == 2
                    && is_string(args[0], layouts)
                    && is_str_ref(args[1], layouts)
                    && is_string(dst, layouts) =>
            {
                Some(StringPlan::AddStr)
            }
            ("Deref", "deref")
                if args.len() == 1
                    && is_ref_to_string(args[0], false, layouts)
                    && is_str_ref(dst, layouts) =>
            {
                Some(StringPlan::AsStr { fallback_import })
            }
            ("Clone", "clone")
                if args.len() == 1
                    && is_ref_to_string(args[0], false, layouts)
                    && is_string(dst, layouts) =>
            {
                Some(StringPlan::Clone { fallback_import })
            }
            ("PartialEq", "eq")
                if args.len() == 2
                    && is_ref_to_string(args[0], false, layouts)
                    && is_ref_to_string(args[1], false, layouts)
                    && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
            {
                Some(StringPlan::Eq { fallback_import })
            }
            _ => None,
        };
    }
    match member_name {
        "new" | "default" if args.is_empty() && is_string(dst, layouts) => Some(StringPlan::New),
        "with_capacity"
            if args.len() == 1
                && matches!(
                    layouts.get(args[0].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::WithCapacity)
        }
        "from" if args.len() == 1 && is_str_ref(args[0], layouts) && is_string(dst, layouts) => {
            Some(StringPlan::FromStr)
        }
        "add"
            if args.len() == 2
                && is_string(args[0], layouts)
                && is_str_ref(args[1], layouts)
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::AddStr)
        }
        "as_str" | "deref"
            if args.len() == 1
                && is_ref_to_string(args[0], false, layouts)
                && is_str_ref(dst, layouts) =>
        {
            Some(StringPlan::AsStr { fallback_import })
        }
        "capacity"
            if args.len() == 1
                && is_ref_to_string(args[0], false, layouts)
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(StringPlan::Capacity { fallback_import })
        }
        "reserve"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(StringPlan::Reserve { fallback_import })
        }
        "shrink_to_fit" if args.len() == 1 && is_ref_to_string(args[0], true, layouts) => {
            Some(StringPlan::ShrinkToFit { fallback_import })
        }
        "push"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Char) =>
        {
            Some(StringPlan::Push { fallback_import })
        }
        "push_str"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && is_str_ref(args[1], layouts) =>
        {
            Some(StringPlan::PushStr { fallback_import })
        }
        "pop" if args.len() == 1 && is_ref_to_string(args[0], true, layouts) => {
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if !matches!(layouts.get(item).kind, VmLayoutKind::Char) {
                return None;
            }
            Some(StringPlan::Pop {
                item_offset,
                fallback_import,
            })
        }
        "truncate"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(StringPlan::Truncate { fallback_import })
        }
        "insert"
            if args.len() == 3
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && matches!(layouts.get(args[2].layout_id).kind, VmLayoutKind::Char) =>
        {
            Some(StringPlan::Insert { fallback_import })
        }
        "insert_str"
            if args.len() == 3
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && is_str_ref(args[2], layouts) =>
        {
            Some(StringPlan::InsertStr { fallback_import })
        }
        "remove"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Char) =>
        {
            Some(StringPlan::Remove { fallback_import })
        }
        "split_off"
            if args.len() == 2
                && is_ref_to_string(args[0], true, layouts)
                && matches!(
                    layouts.get(args[1].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::SplitOff { fallback_import })
        }
        "clear" if args.len() == 1 && is_ref_to_string(args[0], true, layouts) => {
            Some(StringPlan::Clear { fallback_import })
        }
        "clone"
            if args.len() == 1
                && is_ref_to_string(args[0], false, layouts)
                && is_string(dst, layouts) =>
        {
            Some(StringPlan::Clone { fallback_import })
        }
        "eq" if args.len() == 2
            && is_ref_to_string(args[0], false, layouts)
            && is_ref_to_string(args[1], false, layouts)
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(StringPlan::Eq { fallback_import })
        }
        _ => None,
    }
}

#[inline]
unsafe fn take_string_reg(base: *mut u8, slot: SlotRef) -> VmString {
    let s = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<VmString>()) };
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len)
        };
    }
    s
}

#[inline]
fn check_mut_string_ref(
    vm_ref: &crate::image::borrow::VmRef,
    span: Span,
) -> Result<(), BytecodeError> {
    if !vm_ref.is_mutable() {
        return Err(BytecodeError::new(
            "cannot mutate through an immutable reference",
            span,
        ));
    }
    if let Some(header) = unsafe { vm_ref.stack_header() }
        && !unsafe { BorrowHeader::can_overwrite(header) }
    {
        return Err(BytecodeError::new(
            "cannot mutate a value while part of it is referenced",
            span,
        ));
    }
    Ok(())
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
            StringPlan::New => {
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), VmString::new());
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::WithCapacity => {
                let cap =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<usize>()) };
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), VmString::with_capacity(cap));
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::FromStr => {
                let s_ref = unsafe { *base.add(args[0].byte_offset as usize).cast::<VmStrRef>() };
                let owned = VmString::from_str(unsafe { s_ref.as_str() });
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), owned);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::AddStr => {
                let mut a = unsafe { take_string_reg(base, args[0]) };
                let b_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                a.push_str(unsafe { b_ref.as_str() });
                self.exec_drop_register(base, args[1]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), a);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::AsStr { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let s = unsafe { &*s_ptr.cast::<VmString>() };
                let out = unsafe { VmStrRef::from_vm_ref(s.as_str(), vm_ref) }
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                // Lease transferred into `VmStrRef`.
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                unsafe {
                    ptr::write(dst_ptr.cast::<VmStrRef>(), out);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Capacity { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let cap = unsafe { &*s_ptr.cast::<VmString>() }.capacity();
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), cap) };
                Ok(())
            }
            StringPlan::Reserve { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let additional =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                unsafe { (*s_ptr.cast::<VmString>()).reserve(additional) };
                self.exec_drop_register(base, args[0]);
                Ok(())
            }
            StringPlan::ShrinkToFit { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                unsafe { (*s_ptr.cast::<VmString>()).shrink_to_fit() };
                self.exec_drop_register(base, args[0]);
                Ok(())
            }
            StringPlan::Pop {
                item_offset,
                fallback_import,
            } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let popped = unsafe { (*s_ptr.cast::<VmString>()).pop() };
                self.exec_drop_register(base, args[0]);
                match popped {
                    Some(ch) => unsafe {
                        *dst_ptr = 1u8;
                        ptr::write(dst_ptr.add(item_offset as usize).cast::<char>(), ch);
                    },
                    None => unsafe {
                        *dst_ptr = 0u8;
                    },
                }
                Ok(())
            }
            StringPlan::Truncate { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let new_len =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let result = unsafe { (*s_ptr.cast::<VmString>()).truncate(new_len) };
                self.exec_drop_register(base, args[0]);
                result.map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(())
            }
            StringPlan::Insert { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let idx =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let ch =
                    unsafe { ptr::read(base.add(args[2].byte_offset as usize).cast::<char>()) };
                let result = unsafe { (*s_ptr.cast::<VmString>()).insert(idx, ch) };
                self.exec_drop_register(base, args[0]);
                result.map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(())
            }
            StringPlan::InsertStr { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let idx =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let val_ref = unsafe { *base.add(args[2].byte_offset as usize).cast::<VmStrRef>() };
                let result =
                    unsafe { (*s_ptr.cast::<VmString>()).insert_str(idx, val_ref.as_str()) };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[2]);
                result.map_err(|msg| BytecodeError::new(msg, span))?;
                Ok(())
            }
            StringPlan::Remove { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let idx =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let result = unsafe { (*s_ptr.cast::<VmString>()).remove(idx) };
                self.exec_drop_register(base, args[0]);
                let ch = result.map_err(|msg| BytecodeError::new(msg, span))?;
                unsafe { ptr::write(dst_ptr.cast::<char>(), ch) };
                Ok(())
            }
            StringPlan::SplitOff { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                check_mut_string_ref(&vm_ref, span)?;
                let at =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let result = unsafe { (*s_ptr.cast::<VmString>()).split_off(at) };
                self.exec_drop_register(base, args[0]);
                let tail = result.map_err(|msg| BytecodeError::new(msg, span))?;
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), tail);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            StringPlan::Push { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return Err(BytecodeError::new(
                        "cannot mutate through an immutable reference",
                        span,
                    ));
                }
                if let Some(header) = unsafe { vm_ref.stack_header() }
                    && !unsafe { BorrowHeader::can_overwrite(header) }
                {
                    return Err(BytecodeError::new(
                        "cannot mutate a value while part of it is referenced",
                        span,
                    ));
                }
                let ch =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<char>()) };
                unsafe { (*s_ptr.cast::<VmString>()).push(ch) };
                self.exec_drop_register(base, args[0]);
                Ok(())
            }
            StringPlan::PushStr { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return Err(BytecodeError::new(
                        "cannot mutate through an immutable reference",
                        span,
                    ));
                }
                if let Some(header) = unsafe { vm_ref.stack_header() }
                    && !unsafe { BorrowHeader::can_overwrite(header) }
                {
                    return Err(BytecodeError::new(
                        "cannot mutate a value while part of it is referenced",
                        span,
                    ));
                }
                let suffix = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                unsafe { (*s_ptr.cast::<VmString>()).push_str(suffix.as_str()) };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                Ok(())
            }
            StringPlan::Clear { fallback_import } => {
                let Some((vm_ref, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return Err(BytecodeError::new(
                        "cannot mutate through an immutable reference",
                        span,
                    ));
                }
                if let Some(header) = unsafe { vm_ref.stack_header() }
                    && !unsafe { BorrowHeader::can_overwrite(header) }
                {
                    return Err(BytecodeError::new(
                        "cannot mutate a value while part of it is referenced",
                        span,
                    ));
                }
                unsafe { (*s_ptr.cast::<VmString>()).clear() };
                self.exec_drop_register(base, args[0]);
                Ok(())
            }
            StringPlan::Clone { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let cloned = unsafe { &*s_ptr.cast::<VmString>() }.clone();
                self.exec_drop_register(base, args[0]);
                unsafe {
                    ptr::write(dst_ptr.cast::<VmString>(), cloned);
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
                let eq = unsafe { *a_ptr.cast::<VmString>() == *b_ptr.cast::<VmString>() };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), eq) };
                Ok(())
            }
        }
    }
}
