//! Link-time raw plans and execution for `Vec<T>` (and shared owned sequence iterators).

use std::{ptr, rc::Rc};

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        ContainerBorrowLease, RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind,
        VmCursor, VmCursorState,
        key_ops::{CloneDispatch, EqDispatch},
        raw_buf::RawBuf,
    },
    raw_ops,
    vm_op::{DirectLocalBorrow, SlotRef},
};

use super::{
    IterBorrowGuard, SeqCollectionPlan, collection_layout, extract_root_header, ref_to_collection,
    take_collection_reg,
};

pub(super) fn link_vec_specific(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<SeqCollectionPlan> {
    match member_name {
        "with_capacity" if args.len() == 1 => {
            let (kind, entry_layout) = collection_layout(dst.layout_id, layouts)?;
            if kind == VmCollectionKind::Vec
                && matches!(
                    layouts.get(args[0].layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                )
            {
                Some(SeqCollectionPlan::VecWithCapacity { entry_layout })
            } else {
                None
            }
        }
        "capacity" if args.len() == 1 => {
            ref_to_collection(args[0], false, VmCollectionKind::Vec, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            )
            .then_some(SeqCollectionPlan::VecCapacity { fallback_import })
        }
        "reserve" if args.len() == 2 => {
            ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            )
            .then_some(SeqCollectionPlan::VecReserve { fallback_import })
        }
        "swap" if args.len() == 3 => {
            ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            (matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            ) && matches!(
                layouts.get(args[2].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            ))
            .then_some(SeqCollectionPlan::VecSwap { fallback_import })
        }
        "push" if args.len() == 2 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            (args[1].layout_id == elem).then_some(SeqCollectionPlan::VecPush {
                check_refs: layouts.get(elem).contains_refs(),
                fallback_import,
            })
        }
        "pop" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            (item == elem).then_some(SeqCollectionPlan::VecPop {
                item_offset,
                fallback_import,
            })
        }
        "insert" if args.len() == 3 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            if matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            ) && args[2].layout_id == elem
            {
                Some(SeqCollectionPlan::VecInsert {
                    check_refs: layouts.get(elem).contains_refs(),
                    fallback_import,
                })
            } else {
                None
            }
        }
        "remove" | "swap_remove" if args.len() == 2 => {
            let elem = ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            if matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            ) && dst.layout_id == elem
            {
                if member_name == "remove" {
                    Some(SeqCollectionPlan::VecRemove { fallback_import })
                } else {
                    Some(SeqCollectionPlan::VecSwapRemove { fallback_import })
                }
            } else {
                None
            }
        }
        "truncate" if args.len() == 2 => {
            ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            matches!(
                layouts.get(args[1].layout_id).kind,
                VmLayoutKind::Integer(crate::types::IntegerType::Usize)
            )
            .then_some(SeqCollectionPlan::VecTruncate { fallback_import })
        }
        "extend" if args.len() == 2 => {
            let elem0 = ref_to_collection(args[0], true, VmCollectionKind::Vec, layouts)?;
            let (kind1, elem1) = collection_layout(args[1].layout_id, layouts)?;
            (kind1 == VmCollectionKind::Vec && elem0 == elem1).then_some(
                SeqCollectionPlan::VecExtend {
                    check_refs: layouts.get(args[1].layout_id).contains_refs(),
                    fallback_import,
                },
            )
        }
        "from" if args.len() == 1 => {
            let (kind, elem) = collection_layout(dst.layout_id, layouts)?;
            if kind != VmCollectionKind::Vec {
                return None;
            }
            let VmLayoutKind::Array {
                item,
                length,
                stride,
                ..
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            (item == elem).then_some(SeqCollectionPlan::VecFromArray {
                elem_layout: elem,
                length,
                stride,
            })
        }
        "contains" if args.len() == 2 => {
            let elem = ref_to_collection(args[0], false, VmCollectionKind::Vec, layouts)?;
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[1].layout_id).kind else {
                return None;
            };
            if inner != elem || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(SeqCollectionPlan::VecContains {
                eq: EqDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "eq" if args.len() == 2 => {
            let elem0 = ref_to_collection(args[0], false, VmCollectionKind::Vec, layouts)?;
            let elem1 = ref_to_collection(args[1], false, VmCollectionKind::Vec, layouts)?;
            if elem0 != elem1 || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(SeqCollectionPlan::VecEq {
                eq: EqDispatch::resolve(elem0, layouts, module),
                fallback_import,
            })
        }
        "clone" if args.len() == 1 => {
            let elem = ref_to_collection(args[0], false, VmCollectionKind::Vec, layouts)?;
            let (kind, dst_elem) = collection_layout(dst.layout_id, layouts)?;
            (kind == VmCollectionKind::Vec && elem == dst_elem).then_some(
                SeqCollectionPlan::VecClone {
                    clone: CloneDispatch::resolve(dst.layout_id, layouts, module),
                    fallback_import,
                },
            )
        }
        "iter" | "iter_mut" if args.len() == 1 => {
            let mutable = member_name == "iter_mut";
            ref_to_collection(args[0], mutable, VmCollectionKind::Vec, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            )
            .then_some(SeqCollectionPlan::VecIter {
                mutable,
                fallback_import,
            })
        }
        "into_iter" if args.len() == 1 => {
            let (kind, _) = collection_layout(args[0].layout_id, layouts)?;
            (kind == VmCollectionKind::Vec
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::VmCursor { .. }
                ))
            .then_some(SeqCollectionPlan::VecIntoIter)
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_vec_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &SeqCollectionPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        direct_arg1: Option<DirectLocalBorrow>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            SeqCollectionPlan::VecWithCapacity { entry_layout } => {
                let cap =
                    unsafe { ptr::read(base.add(args[0].byte_offset as usize).cast::<usize>()) };
                let buf = RawBuf::try_with_capacity(*entry_layout, self.layouts(), cap)
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let col = VmCollection(RawCollectionCell::new(
                    RawCollectionData::Vec(buf),
                    Rc::clone(&self.linked.layout_table),
                ));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCollection>(), col);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::VecCapacity { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let RawCollectionData::Vec(buf) = (unsafe { &*col.cell().data.get() }) else {
                    unreachable!("expected Vec backing");
                };
                let cap = buf.capacity();
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), cap) };
                Ok(())
            }
            SeqCollectionPlan::VecReserve { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let additional =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!("expected Vec backing");
                };
                let res = buf.try_reserve(additional);
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                res.map_err(|msg| BytecodeError::new(msg, span))
            }
            SeqCollectionPlan::VecSwap { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let a =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let b =
                    unsafe { ptr::read(base.add(args[2].byte_offset as usize).cast::<usize>()) };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!("expected Vec backing");
                };
                if a >= buf.len() || b >= buf.len() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(
                        "sequence swap index is out of bounds",
                        span,
                    ));
                }
                unsafe { buf.swap(a, b) };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecPush {
                check_refs,
                fallback_import,
            } => {
                let Some((target_depth, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let val_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                if *check_refs
                    && let Err(msg) = unsafe {
                        raw_ops::check_no_ref_escape(
                            val_ptr,
                            args[1].layout_id,
                            target_depth,
                            self.layouts(),
                        )
                    }
                {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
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
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecPop {
                item_offset,
                fallback_import,
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                let popped = unsafe { buf.pop_raw(dst_ptr.add(*item_offset as usize)) };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe {
                    *dst_ptr = u8::from(popped);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::VecInsert {
                check_refs,
                fallback_import,
            } => {
                let Some((target_depth, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let index =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let val_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                if *check_refs
                    && let Err(msg) = unsafe {
                        raw_ops::check_no_ref_escape(
                            val_ptr,
                            args[2].layout_id,
                            target_depth,
                            self.layouts(),
                        )
                    }
                {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(msg, span));
                }
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                if index > buf.len() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(
                        format!("sequence index {index} is out of bounds"),
                        span,
                    ));
                }
                unsafe { buf.insert_raw(index, val_ptr) };
                if args[2].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[2].drop_bit_start,
                            args[2].drop_bit_len,
                        );
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecRemove { fallback_import }
            | SeqCollectionPlan::VecSwapRemove { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let index =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                if index >= buf.len() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(
                        format!("sequence index {index} is out of bounds"),
                        span,
                    ));
                }
                if matches!(plan, SeqCollectionPlan::VecRemove { .. }) {
                    unsafe { buf.remove_raw(index, dst_ptr) };
                } else {
                    unsafe { buf.swap_remove_raw(index, dst_ptr) };
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            SeqCollectionPlan::VecTruncate { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let new_len =
                    unsafe { ptr::read(base.add(args[1].byte_offset as usize).cast::<usize>()) };
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                unsafe { buf.truncate(new_len, &cell.layouts) };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecExtend {
                check_refs,
                fallback_import,
            } => {
                let Some((target_depth, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let other_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                if *check_refs
                    && let Err(msg) = unsafe {
                        raw_ops::check_no_ref_escape(
                            other_ptr,
                            args[1].layout_id,
                            target_depth,
                            self.layouts(),
                        )
                    }
                {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let col = unsafe { &*target.cast::<VmCollection>() };
                let cell = col.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let other = unsafe { take_collection_reg(base, args[1]) };
                if let Err(msg) = other.cell().check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::Vec(dst_buf) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                let RawCollectionData::Vec(src_buf) = (unsafe { &mut *other.cell().data.get() })
                else {
                    unreachable!()
                };
                unsafe { dst_buf.append_from(src_buf) };
                drop(other);
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }
            SeqCollectionPlan::VecFromArray {
                elem_layout,
                length,
                stride,
            } => {
                let layouts = Rc::clone(&self.linked.layout_table);
                let mut buf = RawBuf::with_capacity(*elem_layout, &layouts, *length);
                let arr_ptr = unsafe { base.add(args[0].byte_offset as usize) };
                for i in 0..*length {
                    unsafe { buf.push_raw(arr_ptr.add(i * (*stride as usize))) };
                }
                if args[0].drop_bit_len > 0 {
                    unsafe {
                        raw_ops::bits_clear_range(
                            base.cast::<u64>(),
                            args[0].drop_bit_start,
                            args[0].drop_bit_len,
                        );
                    }
                }
                let col =
                    VmCollection(RawCollectionCell::new(RawCollectionData::Vec(buf), layouts));
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCollection>(), col);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::VecContains {
                eq,
                fallback_import,
            } => {
                let (Some((_, vec_target)), Some((_, needle_target))) = (
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?,
                    self.resolve_direct_ref(base, frame_depth, args[1], direct_arg1, false, span)?,
                ) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let found = if eq.is_builtin() {
                    let cell = unsafe { &*vec_target.cast::<VmCollection>() }.cell();
                    let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    let mut hit = false;
                    for i in 0..buf.len() {
                        if unsafe { eq.eq_builtin(buf.elem_ptr(i), needle_target) } {
                            hit = true;
                            break;
                        }
                    }
                    Ok(hit)
                } else {
                    let cell = Rc::clone(unsafe { &*vec_target.cast::<VmCollection>() }.cell());
                    let _guard = IterBorrowGuard::acquire(&cell, span)?;
                    let len = unsafe { &*cell.data.get() }.len();
                    let mut hit = Ok(false);
                    for i in 0..len {
                        let elem_ptr = {
                            let RawCollectionData::Vec(buf) = (unsafe { &*cell.data.get() }) else {
                                unreachable!()
                            };
                            unsafe { buf.elem_ptr(i) }
                        };
                        match unsafe { eq.eq_vm(self, elem_ptr, needle_target, span) } {
                            Ok(true) => {
                                hit = Ok(true);
                                break;
                            }
                            Ok(false) => {}
                            Err(err) => {
                                hit = Err(err);
                                break;
                            }
                        }
                    }
                    hit
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), found?) };
                Ok(())
            }
            SeqCollectionPlan::VecEq {
                eq,
                fallback_import,
            } => {
                let (Some((_, a_target)), Some((_, b_target))) = (
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?,
                    self.resolve_direct_ref(base, frame_depth, args[1], direct_arg1, false, span)?,
                ) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let same = if eq.is_builtin() {
                    let cell_a = unsafe { &*a_target.cast::<VmCollection>() }.cell();
                    let cell_b = unsafe { &*b_target.cast::<VmCollection>() }.cell();
                    let RawCollectionData::Vec(ba) = (unsafe { &*cell_a.data.get() }) else {
                        unreachable!()
                    };
                    let RawCollectionData::Vec(bb) = (unsafe { &*cell_b.data.get() }) else {
                        unreachable!()
                    };
                    if ba.len() != bb.len() {
                        Ok(false)
                    } else {
                        let mut all_eq = true;
                        for i in 0..ba.len() {
                            if !unsafe { eq.eq_builtin(ba.elem_ptr(i), bb.elem_ptr(i)) } {
                                all_eq = false;
                                break;
                            }
                        }
                        Ok(all_eq)
                    }
                } else {
                    let cell_a = Rc::clone(unsafe { &*a_target.cast::<VmCollection>() }.cell());
                    let cell_b = Rc::clone(unsafe { &*b_target.cast::<VmCollection>() }.cell());
                    let len_a = unsafe { &*cell_a.data.get() }.len();
                    let len_b = unsafe { &*cell_b.data.get() }.len();
                    if len_a != len_b {
                        Ok(false)
                    } else {
                        let _ga = IterBorrowGuard::acquire(&cell_a, span)?;
                        let _gb = IterBorrowGuard::acquire(&cell_b, span)?;
                        let mut all_eq = Ok(true);
                        for i in 0..len_a {
                            let pa = {
                                let RawCollectionData::Vec(b) = (unsafe { &*cell_a.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { b.elem_ptr(i) }
                            };
                            let pb = {
                                let RawCollectionData::Vec(b) = (unsafe { &*cell_b.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { b.elem_ptr(i) }
                            };
                            match unsafe { eq.eq_vm(self, pa, pb, span) } {
                                Ok(true) => {}
                                Ok(false) => {
                                    all_eq = Ok(false);
                                    break;
                                }
                                Err(err) => {
                                    all_eq = Err(err);
                                    break;
                                }
                            }
                        }
                        all_eq
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), same?) };
                Ok(())
            }
            SeqCollectionPlan::VecClone {
                clone,
                fallback_import,
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let result = unsafe { clone.clone_raw(self, target, dst_ptr, span) };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                result?;
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            SeqCollectionPlan::VecIter {
                mutable,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if *mutable && !vm_ref.is_mutable() {
                    self.exec_drop_register(base, args[0]);
                    return Err(BytecodeError::new(
                        "cannot mutably borrow through an immutable reference",
                        span,
                    ));
                }
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                let root_depth = unsafe { vm_ref.frame_depth() };
                let root_header = extract_root_header(vm_ref);
                let parent = super::extract_parent_lease(vm_ref);
                let kind = if *mutable {
                    crate::image::containers::BorrowLeaseKind::MutIterator
                } else {
                    crate::image::containers::BorrowLeaseKind::SharedIterator
                };
                let lease = unsafe {
                    ContainerBorrowLease::new_with_kind(cell, kind, root_depth, root_header, parent)
                }
                .map_err(|msg| BytecodeError::new(msg, span));
                self.exec_drop_register(base, args[0]);
                let cursor = VmCursor::new(VmCursorState::SeqBorrow {
                    lease: lease?,
                    index: 0,
                    mutable: *mutable,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            SeqCollectionPlan::VecIntoIter | SeqCollectionPlan::HeapIntoIter => {
                let col = unsafe { take_collection_reg(base, args[0]) };
                col.cell()
                    .check_structural_mutation()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let cursor = VmCursor::new(VmCursorState::SeqOwned {
                    cell: col.0,
                    index: 0,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            _ => unreachable!("non-Vec plan routed to exec_vec_raw"),
        }
    }
}
