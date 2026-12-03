//! Tier 1/2 zero-boxing raw stubs for 24-byte `VmSliceRef` (`&[T]` / `&mut [T]`) methods.

use std::ptr;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    borrow::{VmRefKind, VmSliceRef},
    containers::{VmCursor, VmCursorState, key_ops::EqDispatch},
    raw_ops,
    vm_op::SlotRef,
};

pub(in crate::image) enum SlicePlan {
    Len,
    IsEmpty,
    Iter,
    Contains {
        stride: usize,
        eq: EqDispatch,
        fallback_import: u32,
    },
    Eq {
        stride: usize,
        eq: EqDispatch,
        fallback_import: u32,
    },
}

pub(in crate::image) fn link_slice(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SlicePlan> {
    if !matches!(owner_name, "slice" | "Slice") {
        if owner_name == "PartialEq"
            && member_name == "eq"
            && args.len() == 2
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
            && let (
                VmLayoutKind::SliceRef {
                    item: a_item,
                    stride,
                    ..
                },
                VmLayoutKind::SliceRef { item: b_item, .. },
            ) = (
                &layouts.get(args[0].layout_id).kind,
                &layouts.get(args[1].layout_id).kind,
            )
            && a_item == b_item
        {
            return Some(SlicePlan::Eq {
                stride: *stride as usize,
                eq: EqDispatch::resolve(*a_item, layouts, module),
                fallback_import,
            });
        }
        return None;
    }

    match member_name {
        "len"
            if args.len() == 1
                && matches!(
                    layouts.get(args[0].layout_id).kind,
                    VmLayoutKind::SliceRef { .. }
                )
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            Some(SlicePlan::Len)
        }
        "is_empty"
            if args.len() == 1
                && matches!(
                    layouts.get(args[0].layout_id).kind,
                    VmLayoutKind::SliceRef { .. }
                )
                && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            Some(SlicePlan::IsEmpty)
        }
        "iter"
            if args.len() == 1
                && matches!(
                    layouts.get(args[0].layout_id).kind,
                    VmLayoutKind::SliceRef { .. }
                )
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::VmCursor { .. }
                ) =>
        {
            Some(SlicePlan::Iter)
        }
        "contains"
            if args.len() == 2 && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            let VmLayoutKind::SliceRef { item, stride, .. } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[1].layout_id).kind else {
                return None;
            };
            if inner != item {
                return None;
            }
            Some(SlicePlan::Contains {
                stride: stride as usize,
                eq: EqDispatch::resolve(item, layouts, module),
                fallback_import,
            })
        }
        "eq" if args.len() == 2
            && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            let (
                VmLayoutKind::SliceRef {
                    item: a_item,
                    stride,
                    ..
                },
                VmLayoutKind::SliceRef { item: b_item, .. },
            ) = (
                &layouts.get(args[0].layout_id).kind,
                &layouts.get(args[1].layout_id).kind,
            )
            else {
                return None;
            };
            if a_item != b_item {
                return None;
            }
            Some(SlicePlan::Eq {
                stride: *stride as usize,
                eq: EqDispatch::resolve(*a_item, layouts, module),
                fallback_import,
            })
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_slice_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &SlicePlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        let read_slice = |slot: SlotRef| -> VmSliceRef {
            unsafe { *base.add(slot.byte_offset as usize).cast() }
        };

        match plan {
            SlicePlan::Len => {
                let slice = read_slice(args[0]);
                let len = slice.len;
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            SlicePlan::IsEmpty => {
                let slice = read_slice(args[0]);
                let empty = slice.len == 0;
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            SlicePlan::Iter => {
                let VmLayoutKind::SliceRef { stride, .. } =
                    self.layouts().get(args[0].layout_id).kind
                else {
                    unreachable!()
                };
                let slice = read_slice(args[0]);
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let cursor = VmCursor::new(VmCursorState::SliceBorrow {
                    slice,
                    stride: stride as usize,
                    index: 0,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SlicePlan::Contains {
                stride,
                eq,
                fallback_import,
            } => {
                let slice = read_slice(args[0]);
                let Some((_, needle_ptr)) = self.deref_direct_ref(base, args[1]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if matches!(slice.guard_kind(), VmRefKind::Dynamic(_)) {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let mut found = false;
                if eq.is_builtin() {
                    for i in 0..slice.len {
                        let elem = unsafe { slice.ptr.as_ptr().add(i * *stride) };
                        if unsafe { eq.eq_builtin(elem, needle_ptr) } {
                            found = true;
                            break;
                        }
                    }
                } else {
                    for i in 0..slice.len {
                        let elem = unsafe { slice.ptr.as_ptr().add(i * *stride) };
                        if unsafe { eq.eq_vm(self, elem, needle_ptr, span)? } {
                            found = true;
                            break;
                        }
                    }
                }
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), found) };
                Ok(())
            }
            SlicePlan::Eq {
                stride,
                eq,
                fallback_import,
            } => {
                let a = read_slice(args[0]);
                let b = read_slice(args[1]);
                if matches!(a.guard_kind(), VmRefKind::Dynamic(_))
                    || matches!(b.guard_kind(), VmRefKind::Dynamic(_))
                {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let mut equal = a.len == b.len;
                if equal {
                    if eq.is_builtin() {
                        for i in 0..a.len {
                            let pa = unsafe { a.ptr.as_ptr().add(i * *stride) };
                            let pb = unsafe { b.ptr.as_ptr().add(i * *stride) };
                            if !unsafe { eq.eq_builtin(pa, pb) } {
                                equal = false;
                                break;
                            }
                        }
                    } else {
                        for i in 0..a.len {
                            let pa = unsafe { a.ptr.as_ptr().add(i * *stride) };
                            let pb = unsafe { b.ptr.as_ptr().add(i * *stride) };
                            if !unsafe { eq.eq_vm(self, pa, pb, span)? } {
                                equal = false;
                                break;
                            }
                        }
                    }
                }
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), equal) };
                Ok(())
            }
        }
    }
}
