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
    vm_op::{DirectLocalBorrow, SlotRef},
};

mod btree_ops;
mod extra_ops;
mod hash_ops;
mod lookup;
mod retain;
mod traits;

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
    CollectionClone {
        clone: CloneDispatch,
        fallback_import: u32,
    },
    CollectionEq {
        eq: EqDispatch,
        fallback_import: u32,
    },
    // --- HashMap<K, V> ---
    HashMapInsert {
        key_offset: u32,
        val_offset: u32,
        key_size: u32,
        val_size: u32,
        opt_item_offset: u32,
        check_key_refs: bool,
        check_val_refs: bool,
        key_is_string: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashMapGet {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        mutable: bool,
        str_ref_key: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashMapGetKeyValue {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        str_ref_key: bool,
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
        key_needs_drop: bool,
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
        mutable: bool,
        fallback_import: u32,
    },
    HashMapFieldIter {
        field_offset: u32,
        mutable: bool,
        fallback_import: u32,
    },
    HashMapIntoIter,
    // --- HashSet<T> ---
    HashSetInsert {
        check_refs: bool,
        key_is_string: bool,
        hash: HashDispatch,
        eq: EqDispatch,
        fallback_import: u32,
    },
    HashSetGet {
        opt_item_offset: u32,
        str_ref_key: bool,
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
        entry_needs_drop: bool,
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
        check_key_refs: bool,
        check_val_refs: bool,
        key_is_string: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeMapGet {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        mutable: bool,
        str_ref_key: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeMapGetKeyValue {
        key_offset: u32,
        val_offset: u32,
        opt_item_offset: u32,
        dst_ref0_offset: u32,
        dst_ref1_offset: u32,
        str_ref_key: bool,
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
        key_needs_drop: bool,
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
        mutable: bool,
        fallback_import: u32,
    },
    BTreeMapFieldIter {
        field_offset: u32,
        mutable: bool,
        fallback_import: u32,
    },
    BTreeMapIntoIter,
    // --- BTreeSet<T> ---
    BTreeSetInsert {
        check_refs: bool,
        key_is_string: bool,
        ord: OrdDispatch,
        fallback_import: u32,
    },
    BTreeSetGet {
        opt_item_offset: u32,
        str_ref_key: bool,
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
        entry_needs_drop: bool,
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
    OrderedPopBoundary {
        first: bool,
        opt_item_offset: u32,
        fallback_import: u32,
    },
    Retain {
        kind: VmCollectionKind,
        key_offset: u32,
        val_offset: u32,
        fallback_import: u32,
    },
}

impl MapSetPlan {
    #[inline]
    pub(in crate::image) fn is_non_reentrant(&self) -> bool {
        match self {
            Self::New { .. }
            | Self::Len { .. }
            | Self::IsEmpty { .. }
            | Self::Clear { .. }
            | Self::HashMapIter { .. }
            | Self::HashMapFieldIter { .. }
            | Self::HashMapIntoIter
            | Self::HashSetIter { .. }
            | Self::HashSetIntoIter
            | Self::BTreeMapIter { .. }
            | Self::BTreeMapFieldIter { .. }
            | Self::BTreeMapIntoIter
            | Self::BTreeSetIter { .. }
            | Self::BTreeSetIntoIter
            | Self::OrderedPopBoundary { .. } => true,
            Self::HashMapInsert { hash, eq, .. }
            | Self::HashMapGet { hash, eq, .. }
            | Self::HashMapGetKeyValue { hash, eq, .. }
            | Self::HashMapContainsKey { hash, eq, .. }
            | Self::HashMapRemove { hash, eq, .. }
            | Self::HashSetInsert { hash, eq, .. }
            | Self::HashSetGet { hash, eq, .. }
            | Self::HashSetContains { hash, eq, .. }
            | Self::HashSetRemove { hash, eq, .. } => hash.is_builtin() && eq.is_builtin(),
            Self::HashMapGetCloned {
                hash,
                eq,
                clone_val,
                ..
            } => hash.is_builtin() && eq.is_builtin() && clone_val.is_builtin(),
            Self::BTreeMapInsert { ord, .. }
            | Self::BTreeMapGet { ord, .. }
            | Self::BTreeMapGetKeyValue { ord, .. }
            | Self::BTreeMapContainsKey { ord, .. }
            | Self::BTreeMapRemove { ord, .. }
            | Self::BTreeSetInsert { ord, .. }
            | Self::BTreeSetGet { ord, .. }
            | Self::BTreeSetContains { ord, .. }
            | Self::BTreeSetRemove { ord, .. } => ord.is_builtin(),
            Self::BTreeMapGetCloned { ord, clone_val, .. } => {
                ord.is_builtin() && clone_val.is_builtin()
            }
            Self::BTreeMapBoundaryKey { clone_key, .. } => clone_key.is_builtin(),
            Self::BTreeSetBoundary { clone_elem, .. } => clone_elem.is_builtin(),
            Self::CollectionClone { clone, .. } => clone.is_builtin(),
            Self::CollectionEq { eq, .. } => eq.is_builtin(),
            Self::Retain { .. } => false,
        }
    }

    #[inline]
    pub(in crate::image) fn supports_direct_arg0(&self) -> bool {
        self.is_non_reentrant()
            && !matches!(
                self,
                Self::New { .. }
                    | Self::HashMapGet { .. }
                    | Self::HashMapGetKeyValue { .. }
                    | Self::HashMapIter { .. }
                    | Self::HashMapFieldIter { .. }
                    | Self::HashMapIntoIter
                    | Self::HashSetGet { .. }
                    | Self::HashSetIter { .. }
                    | Self::HashSetIntoIter
                    | Self::BTreeMapGet { .. }
                    | Self::BTreeMapGetKeyValue { .. }
                    | Self::BTreeMapIter { .. }
                    | Self::BTreeMapFieldIter { .. }
                    | Self::BTreeMapIntoIter
                    | Self::BTreeSetGet { .. }
                    | Self::BTreeSetIter { .. }
                    | Self::BTreeSetIntoIter
            )
    }

    #[inline]
    pub(in crate::image) fn supports_direct_arg1(&self) -> bool {
        self.is_non_reentrant()
            && matches!(
                self,
                Self::HashMapGetCloned {
                    str_ref_key: false,
                    ..
                } | Self::HashMapContainsKey {
                    str_ref_key: false,
                    ..
                } | Self::HashMapRemove {
                    str_ref_key: false,
                    ..
                } | Self::HashSetContains {
                    str_ref_key: false,
                    ..
                } | Self::HashSetRemove {
                    str_ref_key: false,
                    ..
                } | Self::BTreeMapGetCloned {
                    str_ref_key: false,
                    ..
                } | Self::BTreeMapContainsKey {
                    str_ref_key: false,
                    ..
                } | Self::BTreeMapRemove {
                    str_ref_key: false,
                    ..
                } | Self::BTreeSetContains {
                    str_ref_key: false,
                    ..
                } | Self::BTreeSetRemove {
                    str_ref_key: false,
                    ..
                } | Self::CollectionEq { .. }
            )
    }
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
    if let Some(plan) = traits::link_trait_call(
        owner_name,
        member_name,
        dst,
        args,
        layouts,
        module,
        fallback_import,
    ) {
        return Some(plan);
    }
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
        "clone" | "eq" => {
            return traits::link_member_trait_call(
                expected_kind,
                member_name,
                dst,
                args,
                layouts,
                module,
                fallback_import,
            );
        }
        "keys" | "values" | "values_mut" => {
            return extra_ops::link_map_field_iter(
                expected_kind,
                member_name,
                dst,
                args,
                layouts,
                fallback_import,
            );
        }
        "pop_first" | "pop_last" => {
            return extra_ops::link_ordered_pop_boundary(
                expected_kind,
                member_name,
                dst,
                args,
                layouts,
                fallback_import,
            );
        }
        "retain" => {
            return retain::link_retain(expected_kind, dst, args, layouts, fallback_import);
        }
        _ => {}
    }

    match expected_kind {
        VmCollectionKind::HashMap => {
            lookup::link_hash_map_lookup(member_name, dst, args, layouts, module, fallback_import)
                .or_else(|| {
                    hash_ops::link_hash_map(
                        member_name,
                        dst,
                        args,
                        layouts,
                        module,
                        fallback_import,
                    )
                })
        }
        VmCollectionKind::HashSet => {
            lookup::link_hash_set_lookup(member_name, dst, args, layouts, module, fallback_import)
                .or_else(|| {
                    hash_ops::link_hash_set(
                        member_name,
                        dst,
                        args,
                        layouts,
                        module,
                        fallback_import,
                    )
                })
        }
        VmCollectionKind::BTreeMap => {
            lookup::link_btree_map_lookup(member_name, dst, args, layouts, module, fallback_import)
                .or_else(|| {
                    btree_ops::link_btree_map(
                        member_name,
                        dst,
                        args,
                        layouts,
                        module,
                        fallback_import,
                    )
                })
        }
        VmCollectionKind::BTreeSet => {
            lookup::link_btree_set_lookup(member_name, dst, args, layouts, module, fallback_import)
                .or_else(|| {
                    btree_ops::link_btree_set(
                        member_name,
                        dst,
                        args,
                        layouts,
                        module,
                        fallback_import,
                    )
                })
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
    #[allow(clippy::too_many_arguments)]
    pub(in crate::image) fn exec_map_set_raw(
        &mut self,
        base: *mut u8,
        frame_depth: u16,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
        direct_arg0: Option<DirectLocalBorrow>,
        direct_arg1: Option<DirectLocalBorrow>,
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
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let len = unsafe { &*(&*target.cast::<VmCollection>()).cell().data.get() }.len();
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<usize>(), len) };
                Ok(())
            }
            MapSetPlan::IsEmpty { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let empty =
                    unsafe { &*(&*target.cast::<VmCollection>()).cell().data.get() }.is_empty();
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), empty) };
                Ok(())
            }
            MapSetPlan::Clear { fallback_import } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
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
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                Ok(())
            }

            MapSetPlan::CollectionClone { .. } | MapSetPlan::CollectionEq { .. } => self
                .exec_map_set_trait_raw(
                    base,
                    frame_depth,
                    dst,
                    plan,
                    args,
                    direct_arg0,
                    direct_arg1,
                    span,
                ),
            MapSetPlan::HashMapFieldIter { .. } | MapSetPlan::BTreeMapFieldIter { .. } => {
                self.exec_map_field_iter_raw(base, dst, plan, args, span)
            }
            MapSetPlan::OrderedPopBoundary {
                first,
                opt_item_offset,
                fallback_import,
            } => self.exec_ordered_pop_boundary_raw(
                base,
                frame_depth,
                dst,
                *first,
                *opt_item_offset,
                *fallback_import,
                args,
                direct_arg0,
                span,
            ),
            MapSetPlan::Retain {
                kind,
                key_offset,
                val_offset,
                fallback_import,
            } => self.exec_map_set_retain_raw(
                base,
                dst,
                *kind,
                *key_offset,
                *val_offset,
                *fallback_import,
                args,
                span,
            ),
            MapSetPlan::HashMapGet { .. }
            | MapSetPlan::HashMapGetKeyValue { .. }
            | MapSetPlan::HashSetGet { .. }
            | MapSetPlan::BTreeMapGet { .. }
            | MapSetPlan::BTreeMapGetKeyValue { .. }
            | MapSetPlan::BTreeSetGet { .. } => {
                self.exec_map_set_lookup_raw(base, dst, plan, args, span)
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
            | MapSetPlan::HashSetIntoIter => self.exec_hash_map_set_raw(
                base,
                frame_depth,
                dst,
                plan,
                args,
                direct_arg0,
                direct_arg1,
                span,
            ),
            _ => self.exec_btree_map_set_raw(
                base,
                frame_depth,
                dst,
                plan,
                args,
                direct_arg0,
                direct_arg1,
                span,
            ),
        }
    }
}
