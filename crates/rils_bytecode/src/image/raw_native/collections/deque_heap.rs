//! Link-time raw plans and execution for `VecDeque<T>` and `BinaryHeap<T>`.

use std::{cmp::Ordering, ptr, rc::Rc};

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        RawCollectionData, VmCollection, VmCollectionKind, VmCursor, VmCursorState,
        key_ops::{CloneDispatch, OrdDispatch},
        ordered_buf::{heap_sift_down_in_place, heap_sift_up_in_place},
    },
    raw_ops,
    vm_op::SlotRef,
};

use super::{
    IterBorrowGuard, SeqCollectionPlan, collection_layout, ref_to_collection, take_collection_reg,
};

pub(super) fn link_deque_specific(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SeqCollectionPlan> {
    match member_name {
        "push_back" | "push_front" if args.len() == 2 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::VecDeque, layouts)?;
            if args[1].layout_id != elem {
                return None;
            }
            if member_name == "push_back" {
                Some(SeqCollectionPlan::DequePushBack { fallback_import })
            } else {
                Some(SeqCollectionPlan::DequePushFront { fallback_import })
            }
        }
        "pop_front" | "pop_back" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::VecDeque, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != elem {
                return None;
            }
            if member_name == "pop_front" {
                Some(SeqCollectionPlan::DequePopFront {
                    item_offset,
                    fallback_import,
                })
            } else {
                Some(SeqCollectionPlan::DequePopBack {
                    item_offset,
                    fallback_import,
                })
            }
        }
        "front_cloned" | "back_cloned" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], false, VmCollectionKind::VecDeque, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != elem {
                return None;
            }
            let clone = CloneDispatch::resolve(elem, layouts, module);
            if member_name == "front_cloned" {
                Some(SeqCollectionPlan::DequeFrontCloned {
                    item_offset,
                    clone,
                    fallback_import,
                })
            } else {
                Some(SeqCollectionPlan::DequeBackCloned {
                    item_offset,
                    clone,
                    fallback_import,
                })
            }
        }
        "into_iter" if args.len() == 1 => {
            let (kind, _) = collection_layout(args[0].layout_id, layouts)?;
            (kind == VmCollectionKind::VecDeque
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::VmCursor { .. }
                ))
            .then_some(SeqCollectionPlan::DequeIntoIter)
        }
        _ => None,
    }
}

pub(super) fn link_heap_specific(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SeqCollectionPlan> {
    match member_name {
        "push" if args.len() == 2 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::BinaryHeap, layouts)?;
            if args[1].layout_id != elem {
                return None;
            }
            Some(SeqCollectionPlan::HeapPush {
                ord: OrdDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "pop" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::BinaryHeap, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != elem {
                return None;
            }
            Some(SeqCollectionPlan::HeapPop {
                item_offset,
                ord: OrdDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "peek_cloned" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], false, VmCollectionKind::BinaryHeap, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != elem {
                return None;
            }
            Some(SeqCollectionPlan::HeapPeekCloned {
                item_offset,
                clone: CloneDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "into_iter" if args.len() == 1 => {
            let (kind, _) = collection_layout(args[0].layout_id, layouts)?;
            (kind == VmCollectionKind::BinaryHeap
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::VmCursor { .. }
                ))
            .then_some(SeqCollectionPlan::HeapIntoIter)
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    pub(super) fn exec_deque_heap_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &SeqCollectionPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            // --- VecDeque<T> ---
            SeqCollectionPlan::DequePushBack { fallback_import }
            | SeqCollectionPlan::DequePushFront { fallback_import } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let val_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let target_depth = unsafe { vm_ref.frame_depth() };
                if let Err(msg) = unsafe {
                    raw_ops::check_no_ref_escape(
                        val_ptr,
                        args[1].layout_id,
                        target_depth,
                        self.layouts(),
                    )
                } {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Deque(deque) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                if matches!(plan, SeqCollectionPlan::DequePushBack { .. }) {
                    unsafe { deque.push_back_raw(val_ptr) };
                } else {
                    unsafe { deque.push_front_raw(val_ptr) };
                }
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
                Ok(())
            }
            SeqCollectionPlan::DequePopFront {
                item_offset,
                fallback_import,
            }
            | SeqCollectionPlan::DequePopBack {
                item_offset,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Deque(deque) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                let popped = if matches!(plan, SeqCollectionPlan::DequePopFront { .. }) {
                    unsafe { deque.pop_front_raw(dst_ptr.add(*item_offset as usize)) }
                } else {
                    unsafe { deque.pop_back_raw(dst_ptr.add(*item_offset as usize)) }
                };
                self.exec_drop_register(base, args[0]);
                unsafe {
                    *dst_ptr = u8::from(popped);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::DequeFrontCloned {
                item_offset,
                clone,
                fallback_import,
            }
            | SeqCollectionPlan::DequeBackCloned {
                item_offset,
                clone,
                fallback_import,
            } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                let elem_ptr = {
                    let RawCollectionData::Deque(deque) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    if deque.is_empty() {
                        None
                    } else if matches!(plan, SeqCollectionPlan::DequeFrontCloned { .. }) {
                        Some(unsafe { deque.elem_ptr(0) })
                    } else {
                        Some(unsafe { deque.elem_ptr(deque.len() - 1) })
                    }
                };
                let res = if let Some(ptr) = elem_ptr {
                    let _guard = if clone.is_builtin() {
                        None
                    } else {
                        Some(IterBorrowGuard::acquire(&cell, span)?)
                    };
                    unsafe {
                        clone
                            .clone_raw(self, ptr, dst_ptr.add(*item_offset as usize), span)
                            .map(|()| true)
                    }
                } else {
                    Ok(false)
                };
                self.exec_drop_register(base, args[0]);
                let present = res?;
                unsafe {
                    *dst_ptr = u8::from(present);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::DequeIntoIter => {
                let col = unsafe { take_collection_reg(base, args[0]) };
                col.cell()
                    .check_structural_mutation()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let cursor = VmCursor::new(VmCursorState::DequeOwned { cell: col.0 });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            // --- BinaryHeap<T> ---
            SeqCollectionPlan::HeapPush {
                ord,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let val_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let target_depth = unsafe { vm_ref.frame_depth() };
                if let Err(msg) = unsafe {
                    raw_ops::check_no_ref_escape(
                        val_ptr,
                        args[1].layout_id,
                        target_depth,
                        self.layouts(),
                    )
                } {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                if ord.is_builtin() {
                    if let Err(msg) = cell.check_structural_mutation() {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        return Err(BytecodeError::new(msg, span));
                    }
                    let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                        unreachable!()
                    };
                    unsafe {
                        buf.push_raw(val_ptr);
                        heap_sift_up_in_place(buf, |a, b| ord.cmp_builtin(a, b));
                    }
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
                    return Ok(());
                }
                // Re-entrant script `Ord`: compute sift path under borrow lease BEFORE mutating!
                let path = {
                    let _guard = IterBorrowGuard::acquire(&cell, span)?;
                    let len = unsafe { &*cell.data.get() }.len();
                    let mut idx = len;
                    let mut path = Vec::new();
                    let mut err_out = None;
                    while idx > 0 {
                        let parent = (idx - 1) / 2;
                        let parent_ptr = {
                            let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() })
                            else {
                                unreachable!()
                            };
                            unsafe { buf.elem_ptr(parent) }
                        };
                        match unsafe { ord.cmp_vm(self, val_ptr, parent_ptr, span) } {
                            Ok(Ordering::Greater) => {
                                path.push(parent);
                                idx = parent;
                            }
                            Ok(_) => break,
                            Err(err) => {
                                err_out = Some(err);
                                break;
                            }
                        }
                    }
                    if let Some(err) = err_out {
                        drop(_guard);
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        return Err(err);
                    }
                    path
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                let mut child = buf.len();
                unsafe { buf.push_raw(val_ptr) };
                if args[1].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[1].drop_bit_start,
                            args[1].drop_bit_len,
                        );
                    }
                }
                for parent in path {
                    unsafe { buf.swap(child, parent) };
                    child = parent;
                }
                self.exec_drop_register(base, args[0]);
                Ok(())
            }
            SeqCollectionPlan::HeapPop {
                item_offset,
                ord,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                if ord.is_builtin() {
                    if let Err(msg) = cell.check_structural_mutation() {
                        self.exec_drop_register(base, args[0]);
                        return Err(BytecodeError::new(msg, span));
                    }
                    let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                        unreachable!()
                    };
                    let popped = if buf.is_empty() {
                        false
                    } else {
                        let last = buf.len() - 1;
                        if last > 0 {
                            unsafe { buf.swap(0, last) };
                        }
                        let ok = unsafe { buf.pop_raw(dst_ptr.add(*item_offset as usize)) };
                        if buf.len() > 1 {
                            unsafe { heap_sift_down_in_place(buf, |a, b| ord.cmp_builtin(a, b)) };
                        }
                        ok
                    };
                    self.exec_drop_register(base, args[0]);
                    unsafe {
                        *dst_ptr = u8::from(popped);
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                let len = unsafe { &*cell.data.get() }.len();
                if len == 0 {
                    self.exec_drop_register(base, args[0]);
                    unsafe {
                        *dst_ptr = 0u8;
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                let remaining = len - 1;
                let path = if remaining > 0 {
                    let _guard = IterBorrowGuard::acquire(&cell, span)?;
                    let repl_ptr = {
                        let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        unsafe { buf.elem_ptr(remaining) }
                    };
                    let mut idx = 0usize;
                    let mut path = Vec::new();
                    let mut err_out = None;
                    while idx * 2 + 1 < remaining {
                        let left = idx * 2 + 1;
                        let right = left + 1;
                        let child = if right < remaining {
                            let (rp, lp) = {
                                let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() })
                                else {
                                    unreachable!()
                                };
                                (unsafe { buf.elem_ptr(right) }, unsafe {
                                    buf.elem_ptr(left)
                                })
                            };
                            match unsafe { ord.cmp_vm(self, rp, lp, span) } {
                                Ok(Ordering::Greater) => right,
                                Ok(_) => left,
                                Err(err) => {
                                    err_out = Some(err);
                                    break;
                                }
                            }
                        } else {
                            left
                        };
                        let child_ptr = {
                            let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() })
                            else {
                                unreachable!()
                            };
                            unsafe { buf.elem_ptr(child) }
                        };
                        match unsafe { ord.cmp_vm(self, child_ptr, repl_ptr, span) } {
                            Ok(Ordering::Greater) => {
                                path.push(child);
                                idx = child;
                            }
                            Ok(_) => break,
                            Err(err) => {
                                err_out = Some(err);
                                break;
                            }
                        }
                    }
                    if let Some(err) = err_out {
                        drop(_guard);
                        self.exec_drop_register(base, args[0]);
                        return Err(err);
                    }
                    path
                } else {
                    Vec::new()
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                if remaining > 0 {
                    unsafe { buf.swap(0, remaining) };
                }
                unsafe { buf.pop_raw(dst_ptr.add(*item_offset as usize)) };
                let mut parent = 0usize;
                for child in path {
                    unsafe { buf.swap(parent, child) };
                    parent = child;
                }
                self.exec_drop_register(base, args[0]);
                unsafe {
                    *dst_ptr = 1u8;
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::HeapPeekCloned {
                item_offset,
                clone,
                fallback_import,
            } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                let elem_ptr = {
                    let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    if buf.is_empty() {
                        None
                    } else {
                        Some(unsafe { buf.elem_ptr(0) })
                    }
                };
                let res = if let Some(ptr) = elem_ptr {
                    let _guard = if clone.is_builtin() {
                        None
                    } else {
                        Some(IterBorrowGuard::acquire(&cell, span)?)
                    };
                    unsafe {
                        clone
                            .clone_raw(self, ptr, dst_ptr.add(*item_offset as usize), span)
                            .map(|()| true)
                    }
                } else {
                    Ok(false)
                };
                self.exec_drop_register(base, args[0]);
                let present = res?;
                unsafe {
                    *dst_ptr = u8::from(present);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            _ => unreachable!("non-VecDeque/BinaryHeap plan routed to exec_deque_heap_raw"),
        }
    }
}
