//! Tier 2 link-time specialized borrowed lookup plans (`get`, `get_mut`, `get_key_value`)
//! for `HashMap<K, V>`, `HashSet<T>`, `BTreeMap<K, V>`, and `BTreeSet<T>`.

use std::{
    ptr::{self, NonNull},
    rc::Rc,
};

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    borrow::{VmRef, VmStrRef},
    containers::{
        BorrowLeaseKind, ContainerBorrowLease, RawCollectionData, VmCollection, VmCollectionKind,
        key_ops::{EqDispatch, HashDispatch, OrdDispatch},
    },
    raw_native::collections::{extract_parent_lease, extract_root_header},
    vm_op::SlotRef,
};

use super::{MapSetPlan, match_query_key, ref_to_map, ref_to_set};

fn match_option_ref(
    dst: SlotRef,
    expected_inner: LayoutId,
    expected_mutable: bool,
    layouts: &LayoutTable,
) -> Option<u32> {
    let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
        return None;
    };
    let VmLayoutKind::VmRef { mutable, inner } = layouts.get(item).kind else {
        return None;
    };
    if mutable != expected_mutable || inner != expected_inner {
        return None;
    }
    Some(item_offset)
}

fn match_option_kv_refs(
    dst: SlotRef,
    key_layout: LayoutId,
    val_layout: LayoutId,
    layouts: &LayoutTable,
) -> Option<(u32, u32, u32)> {
    let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
        return None;
    };
    let VmLayoutKind::Tuple { fields, .. } = &layouts.get(item).kind else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    let VmLayoutKind::VmRef {
        mutable: false,
        inner: k_inner,
    } = layouts.get(fields[0].layout_id).kind
    else {
        return None;
    };
    let VmLayoutKind::VmRef {
        mutable: false,
        inner: v_inner,
    } = layouts.get(fields[1].layout_id).kind
    else {
        return None;
    };
    if k_inner != key_layout || v_inner != val_layout {
        return None;
    }
    Some((item_offset, fields[0].offset, fields[1].offset))
}

pub(super) fn link_hash_map_lookup(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if args.len() != 2 {
        return None;
    }
    match member_name {
        "get" | "get_mut" => {
            let mutable = member_name == "get_mut";
            let info = ref_to_map(args[0], mutable, VmCollectionKind::HashMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let opt_item_offset = match_option_ref(dst, info.val_layout, mutable, layouts)?;
            Some(MapSetPlan::HashMapGet {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset,
                mutable,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "get_key_value" => {
            let info = ref_to_map(args[0], false, VmCollectionKind::HashMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let (opt_item_offset, dst_ref0_offset, dst_ref1_offset) =
                match_option_kv_refs(dst, info.key_layout, info.val_layout, layouts)?;
            Some(MapSetPlan::HashMapGetKeyValue {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        _ => None,
    }
}

pub(super) fn link_hash_set_lookup(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if member_name != "get" || args.len() != 2 {
        return None;
    }
    let elem = ref_to_set(args[0], false, VmCollectionKind::HashSet, layouts)?;
    let str_ref_key = match_query_key(args[1], elem, layouts)?;
    let opt_item_offset = match_option_ref(dst, elem, false, layouts)?;
    Some(MapSetPlan::HashSetGet {
        opt_item_offset,
        str_ref_key,
        hash: HashDispatch::resolve(elem, layouts, module),
        eq: EqDispatch::resolve(elem, layouts, module),
        fallback_import,
    })
}

pub(super) fn link_btree_map_lookup(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if args.len() != 2 {
        return None;
    }
    match member_name {
        "get" | "get_mut" => {
            let mutable = member_name == "get_mut";
            let info = ref_to_map(args[0], mutable, VmCollectionKind::BTreeMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let opt_item_offset = match_option_ref(dst, info.val_layout, mutable, layouts)?;
            Some(MapSetPlan::BTreeMapGet {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset,
                mutable,
                str_ref_key,
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "get_key_value" => {
            let info = ref_to_map(args[0], false, VmCollectionKind::BTreeMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let (opt_item_offset, dst_ref0_offset, dst_ref1_offset) =
                match_option_kv_refs(dst, info.key_layout, info.val_layout, layouts)?;
            Some(MapSetPlan::BTreeMapGetKeyValue {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                str_ref_key,
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        _ => None,
    }
}

pub(super) fn link_btree_set_lookup(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    if member_name != "get" || args.len() != 2 {
        return None;
    }
    let elem = ref_to_set(args[0], false, VmCollectionKind::BTreeSet, layouts)?;
    let str_ref_key = match_query_key(args[1], elem, layouts)?;
    let opt_item_offset = match_option_ref(dst, elem, false, layouts)?;
    Some(MapSetPlan::BTreeSetGet {
        opt_item_offset,
        str_ref_key,
        ord: OrdDispatch::resolve(elem, layouts, module),
        fallback_import,
    })
}

enum LookupOutput {
    Single {
        field_offset: u32,
        mutable: bool,
    },
    KeyValue {
        key_offset: u32,
        val_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
    },
}

impl VirtualMachine<'_> {
    fn drop_lookup_args(&self, base: *mut u8, args: &[SlotRef], str_ref_key: bool) {
        self.drop_vm_ref_slot(base, args[0], None);
        if str_ref_key {
            self.drop_str_ref_slot(base, args[1]);
        } else {
            self.drop_vm_ref_slot(base, args[1], None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_borrowed_lookup(
        &self,
        base: *mut u8,
        dst: SlotRef,
        args: &[SlotRef],
        str_ref_key: bool,
        opt_item_offset: u32,
        output: LookupOutput,
        cell: Rc<crate::image::containers::RawCollectionCell>,
        root_depth: u16,
        root_header: Option<*const crate::image::borrow::BorrowHeader>,
        parent: Option<Rc<ContainerBorrowLease>>,
        entry_ptr: Option<*mut u8>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match entry_ptr {
            Some(entry_ptr) => {
                // Acquire the element lease before releasing `args[0]` so `root_header`
                // and any parent container stay pinned without a zero-borrow gap.
                let lease = unsafe {
                    ContainerBorrowLease::new_with_kind(
                        cell,
                        BorrowLeaseKind::Element,
                        root_depth,
                        root_header,
                        parent,
                    )
                }
                .map_err(|msg| BytecodeError::new(msg, span));
                self.drop_lookup_args(base, args, str_ref_key);
                let lease = lease?;
                unsafe {
                    *dst_ptr = 1u8;
                    let payload_ptr = dst_ptr.add(opt_item_offset as usize);
                    match output {
                        LookupOutput::Single {
                            field_offset,
                            mutable,
                        } => {
                            let target =
                                NonNull::new_unchecked(entry_ptr.add(field_offset as usize));
                            ptr::write(
                                payload_ptr.cast::<VmRef>(),
                                VmRef::new_container(target, lease, mutable),
                            );
                        }
                        LookupOutput::KeyValue {
                            key_offset,
                            val_offset,
                            dst_ref0_offset,
                            dst_ref1_offset,
                        } => {
                            let k_ref = VmRef::new_container(
                                NonNull::new_unchecked(entry_ptr.add(key_offset as usize)),
                                Rc::clone(&lease),
                                false,
                            );
                            let v_ref = VmRef::new_container(
                                NonNull::new_unchecked(entry_ptr.add(val_offset as usize)),
                                lease,
                                false,
                            );
                            ptr::write(
                                payload_ptr.add(dst_ref0_offset as usize).cast::<VmRef>(),
                                k_ref,
                            );
                            ptr::write(
                                payload_ptr.add(dst_ref1_offset as usize).cast::<VmRef>(),
                                v_ref,
                            );
                        }
                    }
                    self.mark_slot_init(base, dst);
                }
            }
            None => {
                self.drop_lookup_args(base, args, str_ref_key);
                unsafe {
                    *dst_ptr = 0u8;
                    self.mark_slot_init(base, dst);
                }
            }
        }
        Ok(())
    }

    pub(super) fn exec_map_set_lookup_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let (
            is_hash,
            key_offset,
            opt_item_offset,
            str_ref_key,
            require_mut,
            output,
            fallback_import,
        ) = match plan {
            MapSetPlan::HashMapGet {
                key_offset,
                val_offset,
                opt_item_offset,
                mutable,
                str_ref_key,
                fallback_import,
                ..
            } => (
                true,
                *key_offset,
                *opt_item_offset,
                *str_ref_key,
                *mutable,
                LookupOutput::Single {
                    field_offset: *val_offset,
                    mutable: *mutable,
                },
                *fallback_import,
            ),
            MapSetPlan::HashMapGetKeyValue {
                key_offset,
                val_offset,
                opt_item_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                str_ref_key,
                fallback_import,
                ..
            } => (
                true,
                *key_offset,
                *opt_item_offset,
                *str_ref_key,
                false,
                LookupOutput::KeyValue {
                    key_offset: *key_offset,
                    val_offset: *val_offset,
                    dst_ref0_offset: *dst_ref0_offset,
                    dst_ref1_offset: *dst_ref1_offset,
                },
                *fallback_import,
            ),
            MapSetPlan::HashSetGet {
                opt_item_offset,
                str_ref_key,
                fallback_import,
                ..
            } => (
                true,
                0,
                *opt_item_offset,
                *str_ref_key,
                false,
                LookupOutput::Single {
                    field_offset: 0,
                    mutable: false,
                },
                *fallback_import,
            ),
            MapSetPlan::BTreeMapGet {
                key_offset,
                val_offset,
                opt_item_offset,
                mutable,
                str_ref_key,
                fallback_import,
                ..
            } => (
                false,
                *key_offset,
                *opt_item_offset,
                *str_ref_key,
                *mutable,
                LookupOutput::Single {
                    field_offset: *val_offset,
                    mutable: *mutable,
                },
                *fallback_import,
            ),
            MapSetPlan::BTreeMapGetKeyValue {
                key_offset,
                val_offset,
                opt_item_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                str_ref_key,
                fallback_import,
                ..
            } => (
                false,
                *key_offset,
                *opt_item_offset,
                *str_ref_key,
                false,
                LookupOutput::KeyValue {
                    key_offset: *key_offset,
                    val_offset: *val_offset,
                    dst_ref0_offset: *dst_ref0_offset,
                    dst_ref1_offset: *dst_ref1_offset,
                },
                *fallback_import,
            ),
            MapSetPlan::BTreeSetGet {
                opt_item_offset,
                str_ref_key,
                fallback_import,
                ..
            } => (
                false,
                0,
                *opt_item_offset,
                *str_ref_key,
                false,
                LookupOutput::Single {
                    field_offset: 0,
                    mutable: false,
                },
                *fallback_import,
            ),
            _ => unreachable!("non-lookup plan routed to exec_map_set_lookup_raw"),
        };

        let Some((vm_ref, col_target)) = self.deref_direct_ref(base, args[0]) else {
            return self.exec_call_native(base, dst, fallback_import, args, span);
        };
        let key_ptr_opt = if str_ref_key {
            None
        } else {
            let Some((_, key_ptr)) = self.deref_direct_ref(base, args[1]) else {
                return self.exec_call_native(base, dst, fallback_import, args, span);
            };
            Some(key_ptr)
        };
        if require_mut && !vm_ref.is_mutable() {
            self.drop_lookup_args(base, args, str_ref_key);
            return Err(BytecodeError::new(
                "cannot mutably borrow through an immutable reference",
                span,
            ));
        }
        let cell = Rc::clone(unsafe { &*col_target.cast::<VmCollection>() }.cell());
        let root_depth = unsafe { vm_ref.frame_depth() };
        let root_header = extract_root_header(vm_ref);
        let parent = extract_parent_lease(vm_ref);

        let entry_result: Result<Option<*mut u8>, BytecodeError> = if is_hash {
            let (hash, eq) = match plan {
                MapSetPlan::HashMapGet { hash, eq, .. }
                | MapSetPlan::HashMapGetKeyValue { hash, eq, .. }
                | MapSetPlan::HashSetGet { hash, eq, .. } => (hash, eq),
                _ => unreachable!(),
            };
            let slot_res = if str_ref_key {
                let s_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                Ok(
                    unsafe {
                        Self::hash_lookup_str_cell(&cell, s_ref.as_str(), key_offset, hash).1
                    },
                )
            } else {
                unsafe {
                    self.hash_lookup(
                        &cell,
                        key_ptr_opt.expect("checked non-str key"),
                        key_offset,
                        hash,
                        eq,
                        span,
                    )
                    .map(|(_, slot)| slot)
                }
            };
            slot_res.map(|slot| {
                slot.map(|slot| {
                    let data = unsafe { &*cell.data.get() };
                    let table = match data {
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                        _ => unreachable!(),
                    };
                    unsafe { table.entries.elem_ptr(slot) }
                })
            })
        } else {
            let ord = match plan {
                MapSetPlan::BTreeMapGet { ord, .. }
                | MapSetPlan::BTreeMapGetKeyValue { ord, .. }
                | MapSetPlan::BTreeSetGet { ord, .. } => ord,
                _ => unreachable!(),
            };
            let pos_res = if str_ref_key {
                let s_ref = unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                Ok(unsafe { Self::ordered_lookup_str_cell(&cell, s_ref.as_str(), key_offset) })
            } else {
                unsafe {
                    self.ordered_lookup(
                        &cell,
                        key_ptr_opt.expect("checked non-str key"),
                        key_offset,
                        ord,
                        span,
                    )
                }
            };
            pos_res.map(|(ci, ei, found)| {
                found.then(|| {
                    let data = unsafe { &*cell.data.get() };
                    let ordered = match data {
                        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                        _ => unreachable!(),
                    };
                    unsafe { ordered.chunks[ci].elem_ptr(ei) }
                })
            })
        };

        let entry_ptr = match entry_result {
            Ok(entry_ptr) => entry_ptr,
            Err(err) => {
                self.drop_lookup_args(base, args, str_ref_key);
                return Err(err);
            }
        };

        self.finish_borrowed_lookup(
            base,
            dst,
            args,
            str_ref_key,
            opt_item_offset,
            output,
            cell,
            root_depth,
            root_header,
            parent,
            entry_ptr,
            span,
        )
    }
}
