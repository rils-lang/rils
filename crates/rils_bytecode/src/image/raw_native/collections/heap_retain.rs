//! Tier 2 zero-`Value` `BinaryHeap::retain` link and execution with bottom-up Floyd heapify.

use std::{
    cmp::Ordering,
    ptr::{self, NonNull},
    rc::Rc,
};

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::{VmCallable, VmRef},
        containers::{
            ContainerBorrowLease, RawCollectionCell, RawCollectionData, VmCollection,
            VmCollectionKind, key_ops::OrdDispatch, ordered_buf::heap_sift_down_from_in_place,
            raw_buf::RawBuf,
        },
        vm_op::SlotRef,
    },
    types::IntegerType,
};

use super::{IterBorrowGuard, SeqCollectionPlan, extract_root_header, ref_to_collection};

pub(super) fn link_heap_retain(
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SeqCollectionPlan> {
    if args.len() != 2
        || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Unit)
        || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
    {
        return None;
    }
    let elem = ref_to_collection(args[0], true, VmCollectionKind::BinaryHeap, layouts)?;
    Some(SeqCollectionPlan::HeapRetain {
        ord: OrdDispatch::resolve(elem, layouts, module),
        fallback_import,
    })
}

#[inline]
unsafe fn heapify_builtin(buf: &mut RawBuf, ord: &OrdDispatch) {
    let len = buf.len();
    for start in (0..len / 2).rev() {
        match ord {
            OrdDispatch::Int(IntegerType::I32) => unsafe {
                heap_sift_down_from_in_place(buf, start, |a, b| {
                    ptr::read(a.cast::<i32>()).cmp(&ptr::read(b.cast::<i32>()))
                });
            },
            OrdDispatch::Int(IntegerType::I64) => unsafe {
                heap_sift_down_from_in_place(buf, start, |a, b| {
                    ptr::read(a.cast::<i64>()).cmp(&ptr::read(b.cast::<i64>()))
                });
            },
            OrdDispatch::Int(IntegerType::Usize) => unsafe {
                heap_sift_down_from_in_place(buf, start, |a, b| {
                    ptr::read(a.cast::<usize>()).cmp(&ptr::read(b.cast::<usize>()))
                });
            },
            OrdDispatch::String => unsafe {
                heap_sift_down_from_in_place(buf, start, |a, b| {
                    (*a.cast::<VmString>()).cmp(&*b.cast::<VmString>())
                });
            },
            _ => unsafe {
                heap_sift_down_from_in_place(buf, start, |a, b| ord.cmp_builtin(a, b));
            },
        }
    }
}

impl VirtualMachine<'_> {
    pub(super) fn exec_heap_retain_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        ord: &OrdDispatch,
        fallback_import: u32,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        if !vm_ref.is_mutable() {
            self.exec_drop_register(base, args[0]);
            self.exec_drop_register(base, args[1]);
            return Err(BytecodeError::new(
                "cannot mutably borrow through an immutable reference",
                span,
            ));
        }
        let callable =
            unsafe { (&*base.add(args[1].byte_offset as usize).cast::<VmCallable>()).clone() };
        let callee_plan = &self.linked.frame_plans[callable.0.function];
        let param_base =
            callee_plan.capture_count + usize::from(callable.0.bound_receiver.is_some());
        let Some(p0_layout) = callee_plan.local_slots.get(param_base).map(|s| s.layout_id) else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        if !matches!(
            self.layouts().get(p0_layout).kind,
            VmLayoutKind::VmRef { .. }
        ) {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        }

        let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
        if let Err(msg) = cell.check_structural_mutation() {
            self.exec_drop_register(base, args[0]);
            self.exec_drop_register(base, args[1]);
            return Err(BytecodeError::new(msg, span));
        }

        let root_depth = unsafe { vm_ref.frame_depth() };
        let root_header = extract_root_header(vm_ref);
        let lease = match unsafe {
            ContainerBorrowLease::new(Rc::clone(&cell), false, root_depth, root_header)
        } {
            Ok(lease) => lease,
            Err(msg) => {
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                return Err(BytecodeError::new(msg, span));
            }
        };

        let len = unsafe { &*cell.data.get() }.len();
        let mut keep = Vec::with_capacity(len);
        let fn_ptr = (&callable as *const VmCallable).cast::<u8>();
        let loop_result: Result<(), BytecodeError> = (|| {
            for i in 0..len {
                let elem_ptr = {
                    let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    unsafe { buf.elem_ptr(i) }
                };
                let elem_ref = VmRef::new_container(
                    unsafe { NonNull::new_unchecked(elem_ptr) },
                    Rc::clone(&lease),
                    false,
                );
                let mut kept = false;
                unsafe {
                    self.call_callable_raw(
                        fn_ptr,
                        &[((&elem_ref as *const VmRef).cast::<u8>(), p0_layout)],
                        (&mut kept as *mut bool).cast::<u8>(),
                        span,
                    )?;
                }
                keep.push(kept);
            }
            Ok(())
        })();

        drop(lease);
        if let Err(err) = loop_result {
            self.exec_drop_register(base, args[0]);
            self.exec_drop_register(base, args[1]);
            return Err(err);
        }

        if let Err(msg) = cell.check_structural_mutation() {
            self.exec_drop_register(base, args[0]);
            self.exec_drop_register(base, args[1]);
            return Err(BytecodeError::new(msg, span));
        }

        let kept_len = {
            let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                unreachable!()
            };
            let mut write = 0usize;
            for (read, &kept) in keep.iter().enumerate() {
                if kept {
                    if write != read {
                        unsafe { buf.swap(write, read) };
                    }
                    write += 1;
                }
            }
            if write < len {
                unsafe { buf.truncate(write, &cell.layouts) };
            }
            if write < len && write > 1 && ord.is_builtin() {
                unsafe { heapify_builtin(buf, ord) };
            }
            write
        };

        let heapify_result = if kept_len < len && kept_len > 1 && !ord.is_builtin() {
            self.heapify_vm(&cell, kept_len, ord, span)
        } else {
            Ok(())
        };

        self.exec_drop_register(base, args[0]);
        self.exec_drop_register(base, args[1]);
        heapify_result
    }

    fn heapify_vm(
        &mut self,
        cell: &Rc<RawCollectionCell>,
        len: usize,
        ord: &OrdDispatch,
        span: Span,
    ) -> Result<(), BytecodeError> {
        for start in (0..len / 2).rev() {
            let mut parent = start;
            loop {
                let left = parent * 2 + 1;
                if left >= len {
                    break;
                }
                let right = left + 1;
                let best = if right < len {
                    let cmp = {
                        let _guard = IterBorrowGuard::acquire(cell, span)?;
                        let (r_ptr, l_ptr) = {
                            let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() })
                            else {
                                unreachable!()
                            };
                            (unsafe { buf.elem_ptr(right) }, unsafe {
                                buf.elem_ptr(left)
                            })
                        };
                        unsafe { ord.cmp_vm(self, r_ptr, l_ptr, span) }?
                    };
                    if cmp == Ordering::Greater {
                        right
                    } else {
                        left
                    }
                } else {
                    left
                };
                let cmp = {
                    let _guard = IterBorrowGuard::acquire(cell, span)?;
                    let (b_ptr, p_ptr) = {
                        let RawCollectionData::Heap(buf) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        (unsafe { buf.elem_ptr(best) }, unsafe {
                            buf.elem_ptr(parent)
                        })
                    };
                    unsafe { ord.cmp_vm(self, b_ptr, p_ptr, span) }?
                };
                if cmp != Ordering::Greater {
                    break;
                }
                cell.check_structural_mutation()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let RawCollectionData::Heap(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                unsafe { buf.swap(parent, best) };
                parent = best;
            }
        }
        Ok(())
    }
}
