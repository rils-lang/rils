//! Tier 2 link-time specialized raw plans for `HashMap<K, V>`, `HashSet<T>`,
//! `BTreeMap<K, V>`, and `BTreeSet<T>`.

use std::{ptr, rc::Rc};

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind,
    containers::{
        RawCollectionData, VmCollection, VmCollectionKind,
        key_ops::{CloneDispatch, EqDispatch, HashDispatch, OrdDispatch},
    },
    raw_ops,
    vm_op::SlotRef,
};

mod btree_ops;
mod hash_ops;

pub(in crate::image) enum MapSetPlan {
    New {
        kind: VmCollectionKind,
        entry_layout: LayoutId,
    },
    Len {
        fallback_import: u32,
    },
    IsEmpty {
        fallback_import: u32,
    },
    Clear {
        fallback_import: u32,
    },
    // --- HashMap<K, V> ---
    HashMapInsert {
        key_offset: u32,
        val_offset: u32,
        key_size: u32,
        val_size: u32,
        opt_item_offset: u32,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashMapGetCloned {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        clone_val: CloneDispatch,
        fallback_import: u32,
    },
    HashMapContainsKey {
        key_offset: u32,
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashMapRemove {
        key_offset: u32,
        val_offset: u32,
        key_layout: LayoutId,
        val_size: u32,
        entry_size: u32,
        opt_item_offset: u32,
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashMapIter {
        key_offset: u32,
        val_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        fallback_import: u32,
    },
    HashMapIntoIter,
    // --- HashSet<T> ---
    HashSetInsert {
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashSetContains {
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashSetRemove {
        entry_layout: LayoutId,
        entry_size: u32,
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashSetIter {
        fallback_import: u32,
    },
    HashSetIntoIter,
    // --- BTreeMap<K, V> ---
    BTreeMapInsert {
        key_offset: u32,
        val_offset: u32,
        key_size: u32,
        val_size: u32,
        entry_size: u32,
        opt_item_offset: u32,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeMapGetCloned {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        str_ref_key: bool,
        ord: OrdDispatch,
        clone_val: CloneDispatch,
        fallback_import: u32,
    },
    BTreeMapContainsKey {
        key_offset: u32,
        str_ref_key: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeMapRemove {
        key_offset: u32,
        val_offset: u32,
        key_layout: LayoutId,
        val_size: u32,
        entry_size: u32,
        opt_item_offset: u32,
        str_ref_key: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeMapBoundaryKey {
        first: bool,
        key_offset: u32,
        opt_item_offset: u32,
        clone_key: CloneDispatch,
        fallback_import: u32,
    },
    BTreeMapIter {
        key_offset: u32,
        val_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        fallback_import: u32,
    },
    BTreeMapIntoIter,
    // --- BTreeSet<T> ---
    BTreeSetInsert {
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeSetContains {
        str_ref_key: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeSetRemove {
        entry_layout: LayoutId,
        entry_size: u32,
        str_ref_key: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeSetBoundary {
        first: bool,
        opt_item_offset: u32,
        clone_elem: CloneDispatch,
        fallback_import: u32,
    },
    BTreeSetIter {
        fallback_import: u32,
    },
    BTreeSetIntoIter,
}

pub(super) struct MapLayoutInfo {
    pub(super) entry_layout: LayoutId,
    pub(super) key_layout: LayoutId,
    pub(super) val_layout: LayoutId,
    pub(super) key_offset: u32,
    pub(super) val_offset: u32,
}

pub(super) fn map_layout_info(
    layout_id: LayoutId,
    expected_kind: VmCollectionKind,
    layouts: &LayoutTable,
) -> Option<MapLayoutInfo> {
    let VmLayoutKind::VmCollection {
        kind,
        entry_layout: Some(entry_layout),
        key_layout: Some(key_layout),
        val_layout: Some(val_layout),
        ..
    } = layouts.get(layout_id).kind
    else {
        return None;
    };
    if kind != expected_kind {
        return None;
    }
    let VmLayoutKind::Tuple { fields, .. } = &layouts.get(entry_layout).kind else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    Some(MapLayoutInfo {
        entry_layout,
        key_layout,
        val_layout,
        key_offset: fields[0].offset,
        val_offset: fields[1].offset,
    })
}

pub(super) fn ref_to_map(
    slot: SlotRef,
    require_mut: bool,
    expected_kind: VmCollectionKind,
    layouts: &LayoutTable,
) -> Option<MapLayoutInfo> {
    let VmLayoutKind::VmRef { mutable, inner } = layouts.get(slot.layout_id).kind else {
        return None;
    };
    if require_mut && !mutable {
        return None;
    }
    map_layout_info(inner, expected_kind, layouts)
}

/// Checks if `arg` is a valid query key for `key_layout`, returning `Some(true)` when
/// querying a `String`-keyed container with a 24B `&str` (`VmStrRef`), `Some(false)` for
/// a standard `&K` `VmRef`, or `None` on mismatch.
pub(super) fn match_query_key(
    arg: SlotRef,
    key_layout: LayoutId,
    layouts: &LayoutTable,
) -> Option<bool> {
    match layouts.get(arg.layout_id).kind {
        VmLayoutKind::StrRef if matches!(layouts.get(key_layout).kind, VmLayoutKind::String) => {
            Some(true)
        }
        VmLayoutKind::VmRef { inner, .. } if inner == key_layout => Some(false),
        _ => None,
    }
}

pub(super) fn ref_to_set(
    slot: SlotRef,
    require_mut: bool,
    expected_kind: VmCollectionKind,
    layouts: &LayoutTable,
) -> Option<LayoutId> {
    let VmLayoutKind::VmRef { mutable, inner } = layouts.get(slot.layout_id).kind else {
        return None;
    };
    if require_mut && !mutable {
        return None;
    }
    match layouts.get(inner).kind {
        VmLayoutKind::VmCollection {
            kind,
            entry_layout: Some(entry_layout),
            ..
        } if kind == expected_kind => Some(entry_layout),
        _ => None,
    }
}

pub(super) fn map_iter_dst_ref_offsets(dst: SlotRef, layouts: &LayoutTable) -> Option<(u32, u32)> {
    let VmLayoutKind::VmCursor {
        item_layout: Some(item_layout),
        ..
    } = layouts.get(dst.layout_id).kind
    else {
        return None;
    };
    let VmLayoutKind::Tuple { fields, .. } = &layouts.get(item_layout).kind else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    if matches!(
        layouts.get(fields[0].layout_id).kind,
        VmLayoutKind::VmRef { .. }
    ) && matches!(
        layouts.get(fields[1].layout_id).kind,
        VmLayoutKind::VmRef { .. }
    ) {
        Some((fields[0].offset, fields[1].offset))
    } else {
        None
    }
}

pub(in crate::image) fn link_map_set(
    owner_name: &str,
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    let expected_kind = match owner_name {
        "HashMap" => VmCollectionKind::HashMap,
        "HashSet" => VmCollectionKind::HashSet,
        "BTreeMap" => VmCollectionKind::BTreeMap,
        "BTreeSet" => VmCollectionKind::BTreeSet,
        _ => return None,
    };

    match member_name {
        "new" | "default" if args.is_empty() => {
            if let VmLayoutKind::VmCollection {
                kind,
                entry_layout: Some(entry_layout),
                ..
            } = layouts.get(dst.layout_id).kind
                && kind == expected_kind
            {
                return Some(MapSetPlan::New { kind, entry_layout });
            }
            return None;
        }
        "len"
            if args.len() == 1
                && matches!(
                    layouts.get(dst.layout_id).kind,
                    VmLayoutKind::Integer(crate::types::IntegerType::Usize)
                ) =>
        {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            if matches!(
                layouts.get(inner).kind,
                VmLayoutKind::VmCollection { kind, .. } if kind == expected_kind
            ) {
                return Some(MapSetPlan::Len { fallback_import });
            }
            return None;
        }
        "is_empty"
            if args.len() == 1 && matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) =>
        {
            let VmLayoutKind::VmRef { inner, .. } = layouts.get(args[0].layout_id).kind else {
                return None;
            };
            if matches!(
                layouts.get(inner).kind,
                VmLayoutKind::VmCollection { kind, .. } if kind == expected_kind
            ) {
                return Some(MapSetPlan::IsEmpty { fallback_import });
            }
            return None;
        }
        "clear" if args.len() == 1 => {
            let VmLayoutKind::VmRef {
                mutable: true,
                inner,
            } = layouts.get(args[0].layout_id).kind
            else {
                return None;
            };
            if matches!(
                layouts.get(inner).kind,
                VmLayoutKind::VmCollection { kind, .. } if kind == expected_kind
            ) {
                return Some(MapSetPlan::Clear { fallback_import });
            }
            return None;
        }
        _ => {}
    }

    match expected_kind {
        VmCollectionKind::HashMap => {
            hash_ops::link_hash_map(member_name, dst, args, layouts, module, fallback_import)
        }
        VmCollectionKind::HashSet => {
            hash_ops::link_hash_set(member_name, dst, args, layouts, module, fallback_import)
        }
        VmCollectionKind::BTreeMap => {
            btree_ops::link_btree_map(member_name, dst, args, layouts, module, fallback_import)
        }
        VmCollectionKind::BTreeSet => {
            btree_ops::link_btree_set(member_name, dst, args, layouts, module, fallback_import)
        }
        _ => None,
    }
}

#[inline]
pub(super) unsafe fn take_collection_reg(base: *mut u8, slot: SlotRef) -> VmCollection {
    let col = unsafe { ptr::read(base.add(slot.byte_offset as usize).cast::<VmCollection>()) };
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len);
        }
    }
    col
}

#[inline]
pub(super) unsafe fn clear_slot_bits(base: *mut u8, slot: SlotRef) {
    if slot.drop_bit_len > 0 {
        unsafe {
            raw_ops::bits_clear_range(base.cast::<u64>(), slot.drop_bit_start, slot.drop_bit_len);
        }
    }
}

impl VirtualMachine<'_> {
    pub(in crate::image) fn exec_map_set_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
        span: Span,
    ) -> Result<(), BytecodeError> {
        let dst_ptr = unsafe { base.add(dst.byte_offset as usize) };
        match plan {
            MapSetPlan::New { kind, entry_layout } => {
                let col = VmCollection::new_empty(
                    *kind,
                    *entry_layout,
                    Rc::clone(&self.linked.layout_table),
                );
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCollection>(), col);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            MapSetPlan::Len { fallback_import } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let len = unsafe { &*(&*target.cast::<VmCollection>()).cell().data.get() }.len();
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            MapSetPlan::IsEmpty { fallback_import } => {
                let Some((_, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let empty =
                    unsafe { &*(&*target.cast::<VmCollection>()).cell().data.get() }.is_empty();
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            MapSetPlan::Clear { fallback_import } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    return Err(BytecodeError::new(msg, span));
                }
                match unsafe { &mut *cell.data.get() } {
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => {
                        t.clear(&cell.layouts)
                    }
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => {
                        o.clear(&cell.layouts)
                    }
                    _ => unreachable!(),
                }
                self.exec_drop_register(base, args[0]);
                Ok(())
            }

            MapSetPlan::HashMapInsert { .. }
            | MapSetPlan::HashMapGetCloned { .. }
            | MapSetPlan::HashMapContainsKey { .. }
            | MapSetPlan::HashMapRemove { .. }
            | MapSetPlan::HashMapIter { .. }
            | MapSetPlan::HashMapIntoIter
            | MapSetPlan::HashSetInsert { .. }
            | MapSetPlan::HashSetContains { .. }
            | MapSetPlan::HashSetRemove { .. }
            | MapSetPlan::HashSetIter { .. }
            | MapSetPlan::HashSetIntoIter => {
                self.exec_hash_map_set_raw(base, dst, plan, args, span)
            }
            _ => self.exec_btree_map_set_raw(base, dst, plan, args, span),
        }
    }
}
