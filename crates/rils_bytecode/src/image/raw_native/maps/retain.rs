//! Tier 2 zero-`Value` `retain` link and execution for `HashMap`, `BTreeMap`, `HashSet`, and `BTreeSet`.

use std::{ptr::NonNull, rc::Rc};

use crate::image::{
    BytecodeError, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    borrow::{VmCallable, VmRef},
    containers::{ContainerBorrowLease, RawCollectionData, VmCollection, VmCollectionKind},
    raw_native::collections::extract_root_header,
    vm_op::SlotRef,
};

use super::{MapSetPlan, ref_to_map, ref_to_set};

pub(super) fn link_retain(
    expected_kind: VmCollectionKind,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if args.len() != 2
        || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Unit)
        || !matches!(layouts.get(args[1].layout_id).kind, VmLayoutKind::Callable)
    {
        return None;
    }
    match expected_kind {
        VmCollectionKind::HashMap | VmCollectionKind::BTreeMap => {
            let info = ref_to_map(args[0], true, expected_kind, layouts)?;
            Some(MapSetPlan::Retain {
                kind: expected_kind,
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                fallback_import,
            })
        }
        VmCollectionKind::HashSet | VmCollectionKind::BTreeSet => {
            ref_to_set(args[0], true, expected_kind, layouts)?;
            Some(MapSetPlan::Retain {
                kind: expected_kind,
                key_offset: 0,
                val_offset: 0,
                fallback_import,
            })
        }
        _ => None,
    }
}

impl VirtualMachine<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_map_set_retain_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        kind: VmCollectionKind,
        key_offset: u32,
        val_offset: u32,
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
        let is_map = matches!(kind, VmCollectionKind::HashMap | VmCollectionKind::BTreeMap);
        let Some(p0_layout) = callee_plan.local_slots.get(param_base).map(|s| s.layout_id) else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        let p1_layout = if is_map {
            let Some(layout) = callee_plan
                .local_slots
                .get(param_base + 1)
                .map(|s| s.layout_id)
            else {
                return self.exec_call_native(base, dst, fallback_import, args, span);
            };
            Some(layout)
        } else {
            None
        };
        if !matches!(
            self.layouts().get(p0_layout).kind,
            VmLayoutKind::VmRef { .. }
        ) || p1_layout
            .is_some_and(|l| !matches!(self.layouts().get(l).kind, VmLayoutKind::VmRef { .. }))
        {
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
        let k_off = key_offset as usize;
        let v_off = val_offset as usize;

        let loop_result: Result<(), BytecodeError> = (|| {
            match kind {
                VmCollectionKind::HashMap | VmCollectionKind::HashSet => {
                    for i in 0..len {
                        let entry_ptr = {
                            let table = match unsafe { &*cell.data.get() } {
                                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                                _ => unreachable!(),
                            };
                            unsafe { table.entries.elem_ptr(i) }
                        };
                        let kept = self.invoke_retain_predicate(
                            fn_ptr, is_map, entry_ptr, k_off, v_off, p0_layout, p1_layout, &lease,
                            span,
                        )?;
                        keep.push(kept);
                    }
                }
                VmCollectionKind::BTreeMap | VmCollectionKind::BTreeSet => {
                    let chunk_lens: Vec<usize> = {
                        let ordered = match unsafe { &*cell.data.get() } {
                            RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                            _ => unreachable!(),
                        };
                        ordered.chunks.iter().map(|c| c.len()).collect()
                    };
                    for (ci, clen) in chunk_lens.into_iter().enumerate() {
                        for ei in 0..clen {
                            let entry_ptr = {
                                let ordered = match unsafe { &*cell.data.get() } {
                                    RawCollectionData::BTreeMap(o)
                                    | RawCollectionData::BTreeSet(o) => o,
                                    _ => unreachable!(),
                                };
                                unsafe { ordered.chunks[ci].elem_ptr(ei) }
                            };
                            let kept = self.invoke_retain_predicate(
                                fn_ptr, is_map, entry_ptr, k_off, v_off, p0_layout, p1_layout,
                                &lease, span,
                            )?;
                            keep.push(kept);
                        }
                    }
                }
                _ => unreachable!(),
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

        match unsafe { &mut *cell.data.get() } {
            RawCollectionData::HashMap(table) | RawCollectionData::HashSet(table) => {
                let mut write = 0usize;
                for (read, &kept) in keep.iter().enumerate() {
                    if kept {
                        if write != read {
                            unsafe { table.entries.swap(write, read) };
                        }
                        write += 1;
                    }
                }
                if write == 0 {
                    table.clear(&cell.layouts);
                } else if write < len {
                    unsafe { table.entries.truncate(write, &cell.layouts) };
                    table.hashes.clear();
                    table.indexed = false;
                }
            }
            RawCollectionData::BTreeMap(ordered) | RawCollectionData::BTreeSet(ordered) => {
                let mut flat_idx = 0usize;
                let mut new_total = 0usize;
                let mut ci = 0usize;
                while ci < ordered.chunks.len() {
                    let chunk = &mut ordered.chunks[ci];
                    let clen = chunk.len();
                    let mut write = 0usize;
                    for read in 0..clen {
                        if keep[flat_idx] {
                            if write != read {
                                unsafe { chunk.swap(write, read) };
                            }
                            write += 1;
                        }
                        flat_idx += 1;
                    }
                    if write == 0 {
                        let mut empty = ordered.chunks.remove(ci);
                        unsafe { empty.drop_all(&cell.layouts) };
                    } else {
                        if write < clen {
                            unsafe { chunk.truncate(write, &cell.layouts) };
                        }
                        new_total += write;
                        ci += 1;
                    }
                }
                ordered.total_len = new_total;
            }
            _ => unreachable!(),
        }

        self.exec_drop_register(base, args[0]);
        self.exec_drop_register(base, args[1]);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_retain_predicate(
        &mut self,
        fn_ptr: *const u8,
        is_map: bool,
        entry_ptr: *mut u8,
        k_off: usize,
        v_off: usize,
        p0_layout: rils_native::LayoutId,
        p1_layout: Option<rils_native::LayoutId>,
        lease: &Rc<ContainerBorrowLease>,
        span: Span,
    ) -> Result<bool, BytecodeError> {
        let mut kept = false;
        if is_map {
            let k_ref = VmRef::new_container(
                unsafe { NonNull::new_unchecked(entry_ptr.add(k_off)) },
                Rc::clone(lease),
                false,
            );
            let v_ref = VmRef::new_container(
                unsafe { NonNull::new_unchecked(entry_ptr.add(v_off)) },
                Rc::clone(lease),
                true,
            );
            unsafe {
                self.call_callable_raw(
                    fn_ptr,
                    &[
                        ((&k_ref as *const VmRef).cast::<u8>(), p0_layout),
                        (
                            (&v_ref as *const VmRef).cast::<u8>(),
                            p1_layout.expect("map predicate expects 2 params"),
                        ),
                    ],
                    (&mut kept as *mut bool).cast::<u8>(),
                    span,
                )?;
            }
        } else {
            let elem_ref = VmRef::new_container(
                unsafe { NonNull::new_unchecked(entry_ptr) },
                Rc::clone(lease),
                false,
            );
            unsafe {
                self.call_callable_raw(
                    fn_ptr,
                    &[((&elem_ref as *const VmRef).cast::<u8>(), p0_layout)],
                    (&mut kept as *mut bool).cast::<u8>(),
                    span,
                )?;
            }
        }
        Ok(kept)
    }
}
