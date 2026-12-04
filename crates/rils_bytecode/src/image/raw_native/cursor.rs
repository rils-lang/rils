//! Tier 2 raw plans for zero-boxing string iterators (`split`, `chars`, `bytes`, `lines`)
//! and cursor `.next()` calls (`Iter::next`, `*IntoIter::next`, `Iterator::next`).

use std::ptr;

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
    borrow::VmStrRef,
    containers::{SPLIT_EMPTY, SPLIT_SINGLE_BYTE, VmCursor, VmCursorState},
    raw_ops,
    vm_op::{DirectLocalBorrow, SlotRef},
};

#[derive(Clone, Copy)]
pub(in crate::image) enum CursorPlan {
    StrSplit,
    StrChars,
    StrBytes,
    StrLines,
    Next {
        item_layout: LayoutId,
        item_offset: u32,
        fallback_import: u32,
    },
}

fn is_str_ref(slot: SlotRef, layouts: &LayoutTable) -> bool {
    matches!(layouts.get(slot.layout_id).kind, VmLayoutKind::StrRef)
}

pub(in crate::image) fn link_cursor(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<CursorPlan> {
    if matches!(owner_name, "str" | "Str") {
        if !matches!(
            layouts.get(dst.layout_id).kind,
            VmLayoutKind::VmCursor { .. }
        ) {
            return None;
        }
        return match member_name {
            "split"
                if args.len() == 2
                    && is_str_ref(args[0], layouts)
                    && is_str_ref(args[1], layouts) =>
            {
                Some(CursorPlan::StrSplit)
            }
            "chars" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrChars)
            }
            "bytes" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrBytes)
            }
            "lines" if args.len() == 1 && is_str_ref(args[0], layouts) => {
                Some(CursorPlan::StrLines)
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
    #[allow(clippy::too_many_arguments)]
    pub(in crate::image) fn exec_cursor_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: CursorPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            CursorPlan::StrSplit => {
                let source =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<VmStrRef>()) };
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let pat_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                let pat_str = unsafe { pat_ref.as_str() };
                let (pattern, single_byte, flags) = if pat_str.len() == 1 {
                    (VmString::new(), pat_str.as_bytes()[0], SPLIT_SINGLE_BYTE)
                } else if pat_str.is_empty() {
                    (VmString::new(), 0, SPLIT_EMPTY)
                } else {
                    (VmString::from_str(pat_str), 0, 0)
                };
                self.drop_str_ref_slot(base, args[1]);
                let cursor = VmCursor::new(VmCursorState::StrSplit {
                    source,
                    pattern,
                    offset: 0,
                    single_byte,
                    flags,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            CursorPlan::StrChars | CursorPlan::StrBytes | CursorPlan::StrLines => {
                let source =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<VmStrRef>()) };
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let state = match plan {
                    CursorPlan::StrChars => VmCursorState::StrChars { source, offset: 0 },
                    CursorPlan::StrBytes => VmCursorState::StrBytes { source, offset: 0 },
                    CursorPlan::StrLines => VmCursorState::StrLines { source, offset: 0 },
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
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, fallback_import, args, span);
                };
                let cursor = unsafe { &mut *target.cast::<VmCursor>() };
                let has_item = unsafe {
                    cursor.next_into_slot(
                        dst_ptr.add(item_offset as usize),
                        item_layout,
                        self.linked,
                    )
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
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
