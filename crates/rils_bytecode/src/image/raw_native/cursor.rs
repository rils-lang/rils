//! Tier 2 raw plans for zero-boxing string iterators (`split`, `chars`, `bytes`, `lines`)
//! and cursor `.next()` calls (`Iter::next`, `*IntoIter::next`, `Iterator::next`).

use std::ptr;

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{VmCursor, VmCursorState},
    raw_ops,
    vm_op::SlotRef,
};

#[derive(Clone, Copy)]
pub(in crate::image) enum CursorPlan {
    StringSplit {
        fallback_import: u32,
    },
    StringChars {
        fallback_import: u32,
    },
    StringBytes {
        fallback_import: u32,
    },
    StringLines {
        fallback_import: u32,
    },
    Next {
        item_layout: LayoutId,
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

pub(in crate::image) fn link_cursor(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<CursorPlan> {
    if matches!(owner_name, "String" | "string") {
        if !matches!(
            layouts.get(dst.layout_id).kind,
            VmLayoutKind::VmCursor { .. }
        ) {
            return None;
        }
        return match member_name {
            "split"
                if args.len() == 2
                    && is_ref_to_string(args[0], layouts)
                    && matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::String) =>
            {
                Some(CursorPlan::StringSplit { fallback_import })
            }
            "chars" if args.len() == 1 && is_ref_to_string(args[0], layouts) => {
                Some(CursorPlan::StringChars { fallback_import })
            }
            "bytes" if args.len() == 1 && is_ref_to_string(args[0], layouts) => {
                Some(CursorPlan::StringBytes { fallback_import })
            }
            "lines" if args.len() == 1 && is_ref_to_string(args[0], layouts) => {
                Some(CursorPlan::StringLines { fallback_import })
            }
            _ => None,
        };
    }

    if member_name == "next"
        && args.len() == 1
        && (VmCursor::is_cursor_type_name(owner_name) || owner_name == "Iterator")
    {
        let VmLayoutKind::VmRef {
            mutable: true,
            inner,
        } = layouts.get(args[0].layout_id).kind
        else {
            return None;
        };
        if !matches!(layouts.get(inner).kind, VmLayoutKind::VmCursor { .. }) {
            return None;
        }
        let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
            return None;
        };
        return Some(CursorPlan::Next {
            item_layout: item,
            item_offset,
            fallback_import,
        });
    }

    None
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_cursor_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: CursorPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            CursorPlan::StringSplit { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let source = unsafe { &*s_ptr.cast::<String>() }.clone();
                let pattern =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<String>()) };
                if args[1].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[1].drop_bit_start,
                            args[1].drop_bit_len,
                        );
                    }
                }
                self.exec_drop_register(base, args[0]);
                let cursor = VmCursor::new(VmCursorState::StringSplit {
                    source,
                    pattern,
                    offset: 0,
                    started: false,
                    finished: false,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::StringChars { fallback_import }
            | CursorPlan::StringBytes { fallback_import }
            | CursorPlan::StringLines { fallback_import } => {
                let Some((_, s_ptr)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let source = unsafe { &*s_ptr.cast::<String>() }.clone();
                self.exec_drop_register(base, args[0]);
                let state = match plan {
                    CursorPlan::StringChars { .. } => {
                        VmCursorState::StringChars { source, offset: 0 }
                    }
                    CursorPlan::StringBytes { .. } => {
                        VmCursorState::StringBytes { source, offset: 0 }
                    }
                    CursorPlan::StringLines { .. } => {
                        VmCursorState::StringLines { source, offset: 0 }
                    }
                    _ => unreachable!(),
                };
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), VmCursor::new(state));
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::Next {
                item_layout,
                item_offset,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                }
                let cursor = unsafe { &mut *target.cast::<VmCursor>() };
                let has_item = unsafe {
                    cursor.next_into_slot(
                        dst_ptr.add(item_offset as usize),
                        item_layout,
                        self.linked,
                    )
                };
                self.exec_drop_register(base, args[0]);
                let has_item = has_item.map_err(|msg| BytecodeError::new(msg, span))?;
                unsafe {
                    *dst_ptr = u8::from(has_item);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
        }
    }
}
