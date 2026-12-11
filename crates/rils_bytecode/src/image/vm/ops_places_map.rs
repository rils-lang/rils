//! Map indexing projection execution (`HashMap<K, V>` and `BTreeMap<K, V>`) for VM places.

use std::{ptr, rc::Rc};

use rils_execution::value::Value;
use rils_native::LayoutId;
use rils_value::DynamicPathStep;

use super::{ops_places::PlaceCursor, *};
use crate::image::{
    borrow::{ModuleSlotOrigin, VmRef, VmStrRef},
    bridge::{self, SlotReadMode},
    containers::{ContainerBorrowLease, RawCollectionData, VmCollection},
    raw_ops,
    vm_op::MapIndexKind,
};

impl VirtualMachine<'_> {
    fn lookup_dynamic_map_slot(
        &mut self,
        is_hash_map: bool,
        owner: &Value,
        key: &Value,
        span: Span,
    ) -> Result<Option<usize>, BytecodeError> {
        let context = Rc::clone(&self.linked.native_context);
        crate::runtime_builtins::lookup_map_slot(
            is_hash_map,
            owner,
            key,
            &context,
            &mut |receiver, trait_name, method, arguments| {
                self.invoke_context_trait(receiver, trait_name, method, arguments, span)
            },
        )
        .map_err(|error| match error {
            crate::runtime_builtins::NativeCallError::Bridge(message) => {
                BytecodeError::new(message, span)
            }
            crate::runtime_builtins::NativeCallError::Callback(error) => error,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn advance_map_index_step(
        &mut self,
        base: *mut u8,
        cursor: PlaceCursor,
        index_off: u32,
        index_layout: LayoutId,
        key_offset: u32,
        val_offset: u32,
        val_layout: LayoutId,
        str_ref_key: bool,
        kind: &MapIndexKind,
        acquire_lease: bool,
        span: Span,
    ) -> Result<PlaceCursor, BytecodeError> {
        let is_hash_map = matches!(kind, MapIndexKind::HashMap { .. });
        match cursor {
            PlaceCursor::Direct {
                ptr,
                layout_id,
                flags,
                header,
                mutable,
                depth,
                heap_guard,
                container_lease,
                ..
            } => {
                // `HeapTempGuard` owns `header`; never pass its raw pointer into a lease
                // that outlives `heap_guard`.
                let root_header = if heap_guard.is_some() { None } else { header };
                if let Some((f, bs)) = flags
                    && !unsafe { raw_ops::bit_get(f, bs) }
                {
                    return Err(BytecodeError::new(
                        "use of moved or uninitialized local",
                        span,
                    ));
                }
                let cell = Rc::clone(unsafe { &*ptr.cast::<VmCollection>() }.cell());
                let entry_ptr = if str_ref_key {
                    let s_ref = unsafe { *base.add(index_off as usize).cast::<VmStrRef>() };
                    match kind {
                        MapIndexKind::HashMap { hash, .. } => {
                            let slot = unsafe {
                                Self::hash_lookup_str_cell(&cell, s_ref.as_str(), key_offset, hash)
                                    .1
                            };
                            slot.map(|slot| {
                                let RawCollectionData::HashMap(table) =
                                    (unsafe { &*cell.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { table.entries.elem_ptr(slot) }
                            })
                        }
                        MapIndexKind::BTreeMap { .. } => {
                            let (ci, ei, found) = unsafe {
                                Self::ordered_lookup_str_cell(&cell, s_ref.as_str(), key_offset)
                            };
                            found.then(|| {
                                let RawCollectionData::BTreeMap(ordered) =
                                    (unsafe { &*cell.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { ordered.chunks[ci].elem_ptr(ei) }
                            })
                        }
                    }
                } else {
                    let key_ref =
                        unsafe { ptr::read(base.add(index_off as usize).cast::<VmRef>()) };
                    if unsafe { key_ref.dynamic_guard() }.is_none() {
                        let key_ptr = key_ref.target.as_ptr();
                        match kind {
                            MapIndexKind::HashMap { hash, eq } => {
                                let (_, slot) = unsafe {
                                    self.hash_lookup(&cell, key_ptr, key_offset, hash, eq, span)?
                                };
                                slot.map(|slot| {
                                    let RawCollectionData::HashMap(table) =
                                        (unsafe { &*cell.data.get() })
                                    else {
                                        unreachable!()
                                    };
                                    unsafe { table.entries.elem_ptr(slot) }
                                })
                            }
                            MapIndexKind::BTreeMap { ord } => {
                                let (ci, ei, found) = unsafe {
                                    self.ordered_lookup(&cell, key_ptr, key_offset, ord, span)?
                                };
                                found.then(|| {
                                    let RawCollectionData::BTreeMap(ordered) =
                                        (unsafe { &*cell.data.get() })
                                    else {
                                        unreachable!()
                                    };
                                    unsafe { ordered.chunks[ci].elem_ptr(ei) }
                                })
                            }
                        }
                    } else {
                        let owner_val = unsafe {
                            bridge::slot_to_value_mode(
                                ptr,
                                layout_id,
                                SlotReadMode::Snapshot,
                                self.linked,
                            )
                            .map_err(|msg| BytecodeError::new(msg, span))?
                        };
                        let key_val = unsafe {
                            bridge::slot_to_value_mode(
                                base.add(index_off as usize),
                                index_layout,
                                SlotReadMode::Snapshot,
                                self.linked,
                            )
                            .map_err(|msg| BytecodeError::new(msg, span))?
                        };
                        let slot =
                            self.lookup_dynamic_map_slot(is_hash_map, &owner_val, &key_val, span)?;
                        slot.and_then(|slot| match unsafe { &*cell.data.get() } {
                            RawCollectionData::HashMap(table) => {
                                Some(unsafe { table.entries.elem_ptr(slot) })
                            }
                            RawCollectionData::BTreeMap(ordered) => {
                                let mut rem = slot;
                                for chunk in &ordered.chunks {
                                    if rem < chunk.len() {
                                        return Some(unsafe { chunk.elem_ptr(rem) });
                                    }
                                    rem -= chunk.len();
                                }
                                None
                            }
                            _ => unreachable!(),
                        })
                    }
                };

                let Some(entry_ptr) = entry_ptr else {
                    return Err(BytecodeError::new("no entry found for key", span));
                };
                let val_ptr = unsafe { entry_ptr.add(val_offset as usize) };
                let lease = if acquire_lease {
                    Some(
                        unsafe {
                            ContainerBorrowLease::new_nested(
                                cell,
                                false,
                                depth,
                                root_header,
                                container_lease,
                            )
                        }
                        .map_err(|msg| BytecodeError::new(msg, span))?,
                    )
                } else {
                    None
                };
                Ok(PlaceCursor::Direct {
                    ptr: val_ptr,
                    layout_id: val_layout,
                    flags: None,
                    header: None,
                    mutable,
                    depth,
                    through_ref: true,
                    via_index: true,
                    origin: ModuleSlotOrigin::Local,
                    heap_guard: None,
                    container_lease: lease,
                    _keep_module: None,
                })
            }
            PlaceCursor::Dynamic {
                reference,
                root_depth,
                root_header,
                mutable,
                ..
            } => {
                let key_val = unsafe {
                    bridge::slot_to_value_mode(
                        base.add(index_off as usize),
                        index_layout,
                        SlotReadMode::Snapshot,
                        self.linked,
                    )
                    .map_err(|msg| BytecodeError::new(msg, span))?
                };
                let owner_val = Value::from_reference(Rc::clone(&reference));
                let slot = self.lookup_dynamic_map_slot(is_hash_map, &owner_val, &key_val, span)?;
                let Some(slot) = slot else {
                    return Err(BytecodeError::new("no entry found for key", span));
                };
                let steps = [DynamicPathStep::Index(slot), DynamicPathStep::Field(1)];
                let projected = reference
                    .project_native_steps(&steps, mutable && reference.mutable)
                    .map_err(|msg| BytecodeError::new(msg, span))?
                    .ok_or_else(|| {
                        BytecodeError::new(
                            "place projection does not match its native reference",
                            span,
                        )
                    })?;
                Ok(PlaceCursor::Dynamic {
                    reference: Rc::new(projected),
                    root_depth,
                    root_header,
                    mutable: mutable && reference.mutable,
                    via_index: true,
                })
            }
        }
    }
}
