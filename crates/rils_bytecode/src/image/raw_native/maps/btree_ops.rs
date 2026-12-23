//! Link-time raw plans and execution for `BTreeMap<K, V>` and `BTreeSet<T>`.

use std::{ptr, rc::Rc};

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::VmStrRef,
        containers::{
            ContainerBorrowLease, RawCollectionCell, RawCollectionData, VmCollection,
            VmCollectionKind, VmCursor, VmCursorState,
            key_ops::{CloneDispatch, OrdDispatch},
            ordered_buf::RawOrderedTable,
        },
        raw_native::collections::{IterBorrowGuard, extract_root_header},
        raw_ops,
        vm_op::{DirectLocalBorrow, SlotRef},
    },
    types::IntegerType,
};

use super::{
    MapSetPlan, clear_slot_bits, map_iter_dst_ref_offsets, map_layout_info, match_query_key,
    ref_to_map, ref_to_set, take_collection_reg,
};

pub(super) fn link_btree_map(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    match member_name {
        "insert" if args.len() == 3 => {
            let info = ref_to_map(args[0], true, VmCollectionKind::BTreeMap, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if args[1].layout_id != info.key_layout
                || args[2].layout_id != info.val_layout
                || item != info.val_layout
            {
                return None;
            }
            let key_layout = layouts.get(info.key_layout);
            let val_layout = layouts.get(info.val_layout);
            Some(MapSetPlan::BTreeMapInsert {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                key_size: key_layout.size,
                val_size: val_layout.size,
                entry_size: layouts.get(info.entry_layout).size,
                opt_item_offset: item_offset,
                check_key_refs: key_layout.contains_refs(),
                check_val_refs: val_layout.contains_refs(),
                key_is_string: matches!(key_layout.kind, VmLayoutKind::String),
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "get_cloned" if args.len() == 2 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::BTreeMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != info.val_layout {
                return None;
            }
            Some(MapSetPlan::BTreeMapGetCloned {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset: item_offset,
                str_ref_key,
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                clone_val: CloneDispatch::resolve(info.val_layout, layouts, module),
                fallback_import,
            })
        }
        "contains_key" if args.len() == 2 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::BTreeMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(MapSetPlan::BTreeMapContainsKey {
                key_offset: info.key_offset,
                str_ref_key,
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "remove" if args.len() == 2 => {
            let info = ref_to_map(args[0], true, VmCollectionKind::BTreeMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != info.val_layout {
                return None;
            }
            Some(MapSetPlan::BTreeMapRemove {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                key_layout: info.key_layout,
                key_needs_drop: layouts.get(info.key_layout).needs_drop(),
                val_size: layouts.get(info.val_layout).size,
                entry_size: layouts.get(info.entry_layout).size,
                opt_item_offset: item_offset,
                str_ref_key,
                ord: OrdDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "first_key_cloned" | "last_key_cloned" if args.len() == 1 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::BTreeMap, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != info.key_layout {
                return None;
            }
            Some(MapSetPlan::BTreeMapBoundaryKey {
                first: member_name == "first_key_cloned",
                key_offset: info.key_offset,
                opt_item_offset: item_offset,
                clone_key: CloneDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "iter" | "iter_mut" if args.len() == 1 => {
            let mutable = member_name == "iter_mut";
            let info = ref_to_map(args[0], mutable, VmCollectionKind::BTreeMap, layouts)?;
            let (dst_ref0_offset, dst_ref1_offset) = map_iter_dst_ref_offsets(dst, layouts)?;
            Some(MapSetPlan::BTreeMapIter {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                mutable,
                fallback_import,
            })
        }
        "into_iter" if args.len() == 1 => {
            map_layout_info(args[0].layout_id, VmCollectionKind::BTreeMap, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            )
            .then_some(MapSetPlan::BTreeMapIntoIter)
        }
        _ => None,
    }
}

pub(super) fn link_btree_set(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    match member_name {
        "insert" if args.len() == 2 => {
            let elem = ref_to_set(args[0], true, VmCollectionKind::BTreeSet, layouts)?;
            if args[1].layout_id != elem
                || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
            {
                return None;
            }
            let elem_layout = layouts.get(elem);
            Some(MapSetPlan::BTreeSetInsert {
                check_refs: elem_layout.contains_refs(),
                key_is_string: matches!(elem_layout.kind, VmLayoutKind::String),
                ord: OrdDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "contains" if args.len() == 2 => {
            let elem = ref_to_set(args[0], false, VmCollectionKind::BTreeSet, layouts)?;
            let str_ref_key = match_query_key(args[1], elem, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(MapSetPlan::BTreeSetContains {
                str_ref_key,
                ord: OrdDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "remove" if args.len() == 2 => {
            let elem = ref_to_set(args[0], true, VmCollectionKind::BTreeSet, layouts)?;
            let str_ref_key = match_query_key(args[1], elem, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            let elem_layout = layouts.get(elem);
            Some(MapSetPlan::BTreeSetRemove {
                entry_layout: elem,
                entry_needs_drop: elem_layout.needs_drop(),
                entry_size: elem_layout.size,
                str_ref_key,
                ord: OrdDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "first_cloned" | "last_cloned" if args.len() == 1 => {
            let elem = ref_to_set(args[0], false, VmCollectionKind::BTreeSet, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != elem {
                return None;
            }
            Some(MapSetPlan::BTreeSetBoundary {
                first: member_name == "first_cloned",
                opt_item_offset: item_offset,
                clone_elem: CloneDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "iter" if args.len() == 1 => {
            ref_to_set(args[0], false, VmCollectionKind::BTreeSet, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            )
            .then_some(MapSetPlan::BTreeSetIter { fallback_import })
        }
        "into_iter" if args.len() == 1 => {
            if matches!(
                layouts.get(args[0].layout_id).kind,
                VmLayoutKind::VmCollection {
                    kind: VmCollectionKind::BTreeSet,
                    ..
                }
            ) && matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            ) {
                Some(MapSetPlan::BTreeSetIntoIter)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[inline(always)]
unsafe fn ordered_lookup_builtin(
    ordered: &RawOrderedTable,
    key_ptr: *const u8,
    key_offset: u32,
    ord: &OrdDispatch,
) -> (usize, usize, bool) {
    let koff = key_offset as usize;
    match ord {
        OrdDispatch::Int(IntegerType::I32) => {
            let k = unsafe { ptr::read(key_ptr.cast::<i32>()) };
            unsafe { ordered.binary_search_i32(k, koff) }
        }
        OrdDispatch::Int(IntegerType::I64) => {
            let k = unsafe { ptr::read(key_ptr.cast::<i64>()) };
            unsafe { ordered.binary_search_i64(k, koff) }
        }
        OrdDispatch::Int(IntegerType::Usize) => {
            let k = unsafe { ptr::read(key_ptr.cast::<usize>()) };
            unsafe { ordered.binary_search_usize(k, koff) }
        }
        OrdDispatch::String => {
            let s = unsafe { (*key_ptr.cast::<VmString>()).as_str() };
            unsafe { ordered.binary_search_str(s, koff) }
        }
        _ => ordered
            .binary_search::<std::convert::Infallible>(|entry_ptr| {
                let kp = unsafe { entry_ptr.add(koff) };
                Ok(unsafe { ord.cmp_builtin(kp, key_ptr) })
            })
            .unwrap(),
    }
}

impl VirtualMachine<'_> {
    /// Zero-allocation `&str` binary search inside a `String`-keyed `BTreeMap`/`BTreeSet`.
    #[inline(always)]
    pub(in crate::image) unsafe fn ordered_lookup_str_cell(
        cell: &RawCollectionCell,
        query: &str,
        key_offset: u32,
    ) -> (usize, usize, bool) {
        let data = unsafe { &*cell.data.get() };
        let ordered = match data {
            RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
            _ => unreachable!(),
        };
        unsafe { ordered.binary_search_str(query, key_offset as usize) }
    }

    /// Binary searches `RawOrderedTable` for `key_ptr`, returning `(chunk_idx, elem_idx, found)`.
    #[inline]
    pub(in crate::image) unsafe fn ordered_lookup(
        &mut self,
        cell: &Rc<RawCollectionCell>,
        key_ptr: *const u8,
        key_offset: u32,
        ord: &OrdDispatch,
        span: Span,
    ) -> Result<(usize, usize, bool), BytecodeError> {
        if ord.is_builtin() {
            let data = unsafe { &*cell.data.get() };
            let ordered = match data {
                RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                _ => unreachable!(),
            };
            return Ok(unsafe { ordered_lookup_builtin(ordered, key_ptr, key_offset, ord) });
        }
        let _guard = IterBorrowGuard::acquire(cell, span)?;
        // Perform binary search without holding any Rust reference to `cell.data` across callbacks.
        let chunk_count = {
            let data = unsafe { &*cell.data.get() };
            let ordered = match data {
                RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                _ => unreachable!(),
            };
            ordered.chunks.len()
        };
        if chunk_count == 0 {
            return Ok((0, 0, false));
        }
        let mut lo = 0usize;
        let mut hi = chunk_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let (last_ptr, last_idx) = {
                let data = unsafe { &*cell.data.get() };
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => unreachable!(),
                };
                let c = &ordered.chunks[mid];
                let idx = c.len() - 1;
                (unsafe { c.elem_ptr(idx).add(key_offset as usize) }, idx)
            };
            match unsafe { ord.cmp_vm(self, last_ptr, key_ptr, span)? } {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Equal => return Ok((mid, last_idx, true)),
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        if lo == chunk_count {
            let last_chunk = chunk_count - 1;
            let last_len = {
                let data = unsafe { &*cell.data.get() };
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => unreachable!(),
                };
                ordered.chunks[last_chunk].len()
            };
            return Ok((last_chunk, last_len, false));
        }
        let chunk_len = {
            let data = unsafe { &*cell.data.get() };
            let ordered = match data {
                RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                _ => unreachable!(),
            };
            ordered.chunks[lo].len()
        };
        let mut c_lo = 0usize;
        let mut c_hi = chunk_len;
        while c_lo < c_hi {
            let mid = c_lo + (c_hi - c_lo) / 2;
            let kp = {
                let data = unsafe { &*cell.data.get() };
                let ordered = match data {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => unreachable!(),
                };
                unsafe { ordered.chunks[lo].elem_ptr(mid).add(key_offset as usize) }
            };
            match unsafe { ord.cmp_vm(self, kp, key_ptr, span)? } {
                std::cmp::Ordering::Less => c_lo = mid + 1,
                std::cmp::Ordering::Equal => return Ok((lo, mid, true)),
                std::cmp::Ordering::Greater => c_hi = mid,
            }
        }
        Ok((lo, c_lo, false))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_btree_map_set_raw(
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
            // --- BTreeMap<K, V> ---
            MapSetPlan::BTreeMapInsert {
                key_offset,
                val_offset,
                key_size,
                val_size,
                entry_size,
                opt_item_offset,
                check_key_refs,
                check_val_refs,
                key_is_string,
                ord,
                fallback_import,
            } => {
                let Some((target_depth, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let key_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let val_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                if (*check_key_refs || *check_val_refs)
                    && let Err(msg) = unsafe {
                        if *check_key_refs {
                            raw_ops::check_no_ref_escape(
                                key_ptr,
                                args[1].layout_id,
                                target_depth,
                                self.layouts(),
                            )
                        } else {
                            Ok(())
                        }
                        .and_then(|()| {
                            if *check_val_refs {
                                raw_ops::check_no_ref_escape(
                                    val_ptr,
                                    args[2].layout_id,
                                    target_depth,
                                    self.layouts(),
                                )
                            } else {
                                Ok(())
                            }
                        })
                    }
                {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(msg, span));
                }
                let (chunk_idx, elem_idx, found, _keep_cell) = if ord.is_builtin() {
                    let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                    let RawCollectionData::BTreeMap(ordered) = (unsafe { &*cell.data.get() })
                    else {
                        unreachable!()
                    };
                    let (ci, ei, found) =
                        unsafe { ordered_lookup_builtin(ordered, key_ptr, *key_offset, ord) };
                    (ci, ei, found, None)
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    match unsafe { self.ordered_lookup(&cell, key_ptr, *key_offset, ord, span) } {
                        Ok((ci, ei, found)) => (ci, ei, found, Some(cell)),
                        Err(err) => {
                            self.drop_vm_ref_slot(base, args[0], direct_arg0);
                            self.exec_drop_register(base, args[1]);
                            self.exec_drop_register(base, args[2]);
                            return Err(err);
                        }
                    }
                };
                let cell: &RawCollectionCell = match &_keep_cell {
                    Some(rc) => rc,
                    None => unsafe { &*target.cast::<VmCollection>() }.cell(),
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::BTreeMap(ordered) = (unsafe { &mut *cell.data.get() })
                else {
                    unreachable!()
                };
                if found {
                    let entry_val = unsafe {
                        ordered.chunks[chunk_idx]
                            .elem_ptr(elem_idx)
                            .add(*val_offset as usize)
                    };
                    unsafe {
                        *dst_ptr = 1u8;
                        if *val_size > 0 {
                            ptr::copy_nonoverlapping(
                                entry_val,
                                dst_ptr.add(*opt_item_offset as usize),
                                *val_size as usize,
                            );
                            ptr::copy_nonoverlapping(val_ptr, entry_val, *val_size as usize);
                        }
                        clear_slot_bits(base, args[2]);
                    }
                    if *key_is_string {
                        self.drop_vm_string_slot(base, args[1]);
                    } else if args[1].drop_bit_len > 0 {
                        self.exec_drop_register(base, args[1]);
                    }
                } else {
                    let mut entry_tmp = [0u128; 8];
                    let mut heap_tmp = Vec::new();
                    let tmp_ptr = if (*entry_size as usize) <= std::mem::size_of_val(&entry_tmp) {
                        entry_tmp.as_mut_ptr().cast::<u8>()
                    } else {
                        heap_tmp.resize((*entry_size as usize).div_ceil(16), 0u128);
                        heap_tmp.as_mut_ptr().cast::<u8>()
                    };
                    unsafe {
                        if *key_size > 0 {
                            ptr::copy_nonoverlapping(
                                key_ptr,
                                tmp_ptr.add(*key_offset as usize),
                                *key_size as usize,
                            );
                        }
                        if *val_size > 0 {
                            ptr::copy_nonoverlapping(
                                val_ptr,
                                tmp_ptr.add(*val_offset as usize),
                                *val_size as usize,
                            );
                        }
                        ordered.insert_at(chunk_idx, elem_idx, tmp_ptr, &cell.layouts);
                        clear_slot_bits(base, args[1]);
                        clear_slot_bits(base, args[2]);
                        *dst_ptr = 0u8;
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            MapSetPlan::BTreeMapGetCloned {
                key_offset,
                val_offset,
                opt_item_offset,
                str_ref_key,
                ord,
                clone_val,
                fallback_import,
            } => {
                let Some((_, map_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let all_builtin = ord.is_builtin() && clone_val.is_builtin();
                let res = if all_builtin {
                    let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                    let (ci, ei, found) = if *str_ref_key {
                        let s_ref =
                            unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                        unsafe { Self::ordered_lookup_str_cell(cell, s_ref.as_str(), *key_offset) }
                    } else {
                        let Some((_, key_ptr)) = self.resolve_direct_ref(
                            base,
                            frame_depth,
                            args[1],
                            direct_arg1,
                            false,
                            span,
                        )?
                        else {
                            return self.exec_call_native(base, dst, *fallback_import, args, span);
                        };
                        let RawCollectionData::BTreeMap(ordered) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        unsafe { ordered_lookup_builtin(ordered, key_ptr, *key_offset, ord) }
                    };
                    if found {
                        let val_ptr = {
                            let RawCollectionData::BTreeMap(o) = (unsafe { &*cell.data.get() })
                            else {
                                unreachable!()
                            };
                            unsafe { o.chunks[ci].elem_ptr(ei).add(*val_offset as usize) }
                        };
                        unsafe {
                            clone_val
                                .clone_raw(
                                    self,
                                    val_ptr,
                                    dst_ptr.add(*opt_item_offset as usize),
                                    span,
                                )
                                .map(|()| true)
                        }
                    } else {
                        Ok(false)
                    }
                } else {
                    let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                    let lookup = if *str_ref_key {
                        let s_ref =
                            unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                        Ok(unsafe {
                            Self::ordered_lookup_str_cell(&cell, s_ref.as_str(), *key_offset)
                        })
                    } else {
                        let Some((_, key_ptr)) = self.resolve_direct_ref(
                            base,
                            frame_depth,
                            args[1],
                            direct_arg1,
                            false,
                            span,
                        )?
                        else {
                            return self.exec_call_native(base, dst, *fallback_import, args, span);
                        };
                        unsafe { self.ordered_lookup(&cell, key_ptr, *key_offset, ord, span) }
                    };
                    lookup.and_then(|(ci, ei, found)| {
                        if !found {
                            return Ok(false);
                        }
                        let val_ptr = {
                            let RawCollectionData::BTreeMap(o) = (unsafe { &*cell.data.get() })
                            else {
                                unreachable!()
                            };
                            unsafe { o.chunks[ci].elem_ptr(ei).add(*val_offset as usize) }
                        };
                        let _guard = if clone_val.is_builtin() {
                            None
                        } else {
                            Some(IterBorrowGuard::acquire(&cell, span)?)
                        };
                        unsafe {
                            clone_val
                                .clone_raw(
                                    self,
                                    val_ptr,
                                    dst_ptr.add(*opt_item_offset as usize),
                                    span,
                                )
                                .map(|()| true)
                        }
                    })
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                let present = res?;
                unsafe {
                    *dst_ptr = u8::from(present);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            MapSetPlan::BTreeMapContainsKey {
                key_offset,
                str_ref_key,
                ord,
                fallback_import,
            } => {
                let Some((_, map_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let res = if *str_ref_key {
                    let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    Ok(unsafe { Self::ordered_lookup_str_cell(cell, s_ref.as_str(), *key_offset) })
                } else {
                    let Some((_, key_ptr)) = self.resolve_direct_ref(
                        base,
                        frame_depth,
                        args[1],
                        direct_arg1,
                        false,
                        span,
                    )?
                    else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    if ord.is_builtin() {
                        let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeMap(ordered) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        Ok(unsafe { ordered_lookup_builtin(ordered, key_ptr, *key_offset, ord) })
                    } else {
                        let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                        unsafe { self.ordered_lookup(&cell, key_ptr, *key_offset, ord, span) }
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                let (_, _, found) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), found) };
                Ok(())
            }
            MapSetPlan::BTreeMapRemove {
                key_offset,
                val_offset,
                key_layout,
                key_needs_drop,
                val_size,
                entry_size,
                opt_item_offset,
                str_ref_key,
                ord,
                fallback_import,
            } => {
                let Some((_, map_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let (ci, ei, found, _keep_cell) = if *str_ref_key {
                    let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    let (ci, ei, found) =
                        unsafe { Self::ordered_lookup_str_cell(cell, s_ref.as_str(), *key_offset) };
                    (ci, ei, found, None)
                } else {
                    let Some((_, key_ptr)) = self.resolve_direct_ref(
                        base,
                        frame_depth,
                        args[1],
                        direct_arg1,
                        false,
                        span,
                    )?
                    else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    if ord.is_builtin() {
                        let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeMap(ordered) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        let (ci, ei, found) =
                            unsafe { ordered_lookup_builtin(ordered, key_ptr, *key_offset, ord) };
                        (ci, ei, found, None)
                    } else {
                        let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                        match unsafe { self.ordered_lookup(&cell, key_ptr, *key_offset, ord, span) }
                        {
                            Ok((ci, ei, found)) => (ci, ei, found, Some(cell)),
                            Err(err) => {
                                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                                return Err(err);
                            }
                        }
                    }
                };
                if !found {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *str_ref_key {
                        self.drop_str_ref_slot(base, args[1]);
                    } else {
                        self.drop_vm_ref_slot(base, args[1], direct_arg1);
                    }
                    unsafe {
                        *dst_ptr = 0u8;
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                }
                let cell: &RawCollectionCell = match &_keep_cell {
                    Some(rc) => rc,
                    None => unsafe { &*map_target.cast::<VmCollection>() }.cell(),
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *str_ref_key {
                        self.drop_str_ref_slot(base, args[1]);
                    } else {
                        self.drop_vm_ref_slot(base, args[1], direct_arg1);
                    }
                    return Err(BytecodeError::new(msg, span));
                }
                let mut entry_tmp = [0u128; 8];
                let mut heap_tmp = Vec::new();
                let tmp_ptr = if (*entry_size as usize) <= std::mem::size_of_val(&entry_tmp) {
                    entry_tmp.as_mut_ptr().cast::<u8>()
                } else {
                    heap_tmp.resize((*entry_size as usize).div_ceil(16), 0u128);
                    heap_tmp.as_mut_ptr().cast::<u8>()
                };
                let RawCollectionData::BTreeMap(ordered) = (unsafe { &mut *cell.data.get() })
                else {
                    unreachable!()
                };
                unsafe {
                    ordered.remove_at(ci, ei, tmp_ptr, &cell.layouts);
                    if *key_needs_drop {
                        raw_ops::drop_fully_initialized(
                            tmp_ptr.add(*key_offset as usize),
                            *key_layout,
                            self.layouts(),
                        );
                    }
                    *dst_ptr = 1u8;
                    if *val_size > 0 {
                        ptr::copy_nonoverlapping(
                            tmp_ptr.add(*val_offset as usize),
                            dst_ptr.add(*opt_item_offset as usize),
                            *val_size as usize,
                        );
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            MapSetPlan::BTreeMapBoundaryKey {
                first,
                key_offset,
                opt_item_offset,
                clone_key,
                fallback_import,
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let res = if clone_key.is_builtin() {
                    let entry_ptr = {
                        let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeMap(o) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        if *first {
                            unsafe { o.first_ptr() }
                        } else {
                            unsafe { o.last_ptr() }
                        }
                    };
                    if let Some(ep) = entry_ptr {
                        unsafe {
                            clone_key
                                .clone_raw(
                                    self,
                                    ep.add(*key_offset as usize),
                                    dst_ptr.add(*opt_item_offset as usize),
                                    span,
                                )
                                .map(|()| true)
                        }
                    } else {
                        Ok(false)
                    }
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    let entry_ptr = {
                        let RawCollectionData::BTreeMap(o) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        if *first {
                            unsafe { o.first_ptr() }
                        } else {
                            unsafe { o.last_ptr() }
                        }
                    };
                    if let Some(ep) = entry_ptr {
                        let _guard = IterBorrowGuard::acquire(&cell, span)?;
                        unsafe {
                            clone_key
                                .clone_raw(
                                    self,
                                    ep.add(*key_offset as usize),
                                    dst_ptr.add(*opt_item_offset as usize),
                                    span,
                                )
                                .map(|()| true)
                        }
                    } else {
                        Ok(false)
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                let present = res?;
                unsafe {
                    *dst_ptr = u8::from(present);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            MapSetPlan::BTreeMapIter {
                key_offset,
                val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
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
                let parent = super::super::collections::extract_parent_lease(vm_ref);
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
                let cursor = VmCursor::new(VmCursorState::OrderedMapBorrow {
                    lease: lease?,
                    chunk_idx: 0,
                    elem_idx: 0,
                    key_offset: *key_offset,
                    val_offset: *val_offset,
                    dst_ref0_offset: *dst_ref0_offset,
                    dst_ref1_offset: *dst_ref1_offset,
                    mutable: *mutable,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            MapSetPlan::BTreeMapIntoIter | MapSetPlan::BTreeSetIntoIter => {
                let col = unsafe { take_collection_reg(base, args[0]) };
                col.cell()
                    .check_structural_mutation()
                    .map_err(|msg| BytecodeError::new(msg, span))?;
                let cursor = VmCursor::new(VmCursorState::OrderedOwned {
                    cell: col.0,
                    chunk_idx: 0,
                    elem_idx: 0,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }

            // --- BTreeSet<T> ---
            MapSetPlan::BTreeSetInsert {
                check_refs,
                key_is_string,
                ord,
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
                let (ci, ei, found, _keep_cell) = if ord.is_builtin() {
                    let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                    let RawCollectionData::BTreeSet(ordered) = (unsafe { &*cell.data.get() })
                    else {
                        unreachable!()
                    };
                    let (ci, ei, found) =
                        unsafe { ordered_lookup_builtin(ordered, val_ptr, 0, ord) };
                    (ci, ei, found, None)
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    match unsafe { self.ordered_lookup(&cell, val_ptr, 0, ord, span) } {
                        Ok((ci, ei, found)) => (ci, ei, found, Some(cell)),
                        Err(err) => {
                            self.drop_vm_ref_slot(base, args[0], direct_arg0);
                            self.exec_drop_register(base, args[1]);
                            return Err(err);
                        }
                    }
                };
                if found {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *key_is_string {
                        self.drop_vm_string_slot(base, args[1]);
                    } else if args[1].drop_bit_len > 0 {
                        self.exec_drop_register(base, args[1]);
                    }
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                    return Ok(());
                }
                let cell: &RawCollectionCell = match &_keep_cell {
                    Some(rc) => rc,
                    None => unsafe { &*target.cast::<VmCollection>() }.cell(),
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    self.exec_drop_register(base, args[1]);
                    return Err(BytecodeError::new(msg, span));
                }
                let RawCollectionData::BTreeSet(ordered) = (unsafe { &mut *cell.data.get() })
                else {
                    unreachable!()
                };
                unsafe {
                    ordered.insert_at(ci, ei, val_ptr, &cell.layouts);
                    clear_slot_bits(base, args[1]);
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), true) };
                Ok(())
            }
            MapSetPlan::BTreeSetContains {
                str_ref_key,
                ord,
                fallback_import,
            } => {
                let Some((_, set_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let res = if *str_ref_key {
                    let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    Ok(unsafe { Self::ordered_lookup_str_cell(cell, s_ref.as_str(), 0) })
                } else {
                    let Some((_, val_ptr)) = self.resolve_direct_ref(
                        base,
                        frame_depth,
                        args[1],
                        direct_arg1,
                        false,
                        span,
                    )?
                    else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    if ord.is_builtin() {
                        let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeSet(ordered) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        Ok(unsafe { ordered_lookup_builtin(ordered, val_ptr, 0, ord) })
                    } else {
                        let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                        unsafe { self.ordered_lookup(&cell, val_ptr, 0, ord, span) }
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                let (_, _, found) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), found) };
                Ok(())
            }
            MapSetPlan::BTreeSetRemove {
                entry_layout,
                entry_needs_drop,
                entry_size,
                str_ref_key,
                ord,
                fallback_import,
            } => {
                let Some((_, set_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let (ci, ei, found, _keep_cell) = if *str_ref_key {
                    let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    let (ci, ei, found) =
                        unsafe { Self::ordered_lookup_str_cell(cell, s_ref.as_str(), 0) };
                    (ci, ei, found, None)
                } else {
                    let Some((_, val_ptr)) = self.resolve_direct_ref(
                        base,
                        frame_depth,
                        args[1],
                        direct_arg1,
                        false,
                        span,
                    )?
                    else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    if ord.is_builtin() {
                        let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeSet(ordered) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        let (ci, ei, found) =
                            unsafe { ordered_lookup_builtin(ordered, val_ptr, 0, ord) };
                        (ci, ei, found, None)
                    } else {
                        let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                        match unsafe { self.ordered_lookup(&cell, val_ptr, 0, ord, span) } {
                            Ok((ci, ei, found)) => (ci, ei, found, Some(cell)),
                            Err(err) => {
                                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                                return Err(err);
                            }
                        }
                    }
                };
                if !found {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *str_ref_key {
                        self.drop_str_ref_slot(base, args[1]);
                    } else {
                        self.drop_vm_ref_slot(base, args[1], direct_arg1);
                    }
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                    return Ok(());
                }
                let cell: &RawCollectionCell = match &_keep_cell {
                    Some(rc) => rc,
                    None => unsafe { &*set_target.cast::<VmCollection>() }.cell(),
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *str_ref_key {
                        self.drop_str_ref_slot(base, args[1]);
                    } else {
                        self.drop_vm_ref_slot(base, args[1], direct_arg1);
                    }
                    return Err(BytecodeError::new(msg, span));
                }
                let mut entry_tmp = [0u128; 8];
                let mut heap_tmp = Vec::new();
                let tmp_ptr = if (*entry_size as usize) <= std::mem::size_of_val(&entry_tmp) {
                    entry_tmp.as_mut_ptr().cast::<u8>()
                } else {
                    heap_tmp.resize((*entry_size as usize).div_ceil(16), 0u128);
                    heap_tmp.as_mut_ptr().cast::<u8>()
                };
                let RawCollectionData::BTreeSet(ordered) = (unsafe { &mut *cell.data.get() })
                else {
                    unreachable!()
                };
                unsafe {
                    ordered.remove_at(ci, ei, tmp_ptr, &cell.layouts);
                    if *entry_needs_drop {
                        raw_ops::drop_fully_initialized(tmp_ptr, *entry_layout, self.layouts());
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                unsafe { ptr::write(dst_ptr.cast::<bool>(), true) };
                Ok(())
            }
            MapSetPlan::BTreeSetBoundary {
                first,
                opt_item_offset,
                clone_elem,
                fallback_import,
            } => {
                let Some((_, target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let res = if clone_elem.is_builtin() {
                    let elem_ptr = {
                        let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                        let RawCollectionData::BTreeSet(o) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        if *first {
                            unsafe { o.first_ptr() }
                        } else {
                            unsafe { o.last_ptr() }
                        }
                    };
                    if let Some(ep) = elem_ptr {
                        unsafe {
                            clone_elem
                                .clone_raw(self, ep, dst_ptr.add(*opt_item_offset as usize), span)
                                .map(|()| true)
                        }
                    } else {
                        Ok(false)
                    }
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    let elem_ptr = {
                        let RawCollectionData::BTreeSet(o) = (unsafe { &*cell.data.get() }) else {
                            unreachable!()
                        };
                        if *first {
                            unsafe { o.first_ptr() }
                        } else {
                            unsafe { o.last_ptr() }
                        }
                    };
                    if let Some(ep) = elem_ptr {
                        let _guard = IterBorrowGuard::acquire(&cell, span)?;
                        unsafe {
                            clone_elem
                                .clone_raw(self, ep, dst_ptr.add(*opt_item_offset as usize), span)
                                .map(|()| true)
                        }
                    } else {
                        Ok(false)
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                let present = res?;
                unsafe {
                    *dst_ptr = u8::from(present);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            MapSetPlan::BTreeSetIter { fallback_import } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                let root_depth = unsafe { vm_ref.frame_depth() };
                let root_header = extract_root_header(vm_ref);
                let lease =
                    unsafe { ContainerBorrowLease::new(cell, true, root_depth, root_header) }
                        .map_err(|msg| BytecodeError::new(msg, span));
                self.exec_drop_register(base, args[0]);
                let cursor = VmCursor::new(VmCursorState::OrderedSetBorrow {
                    lease: lease?,
                    chunk_idx: 0,
                    elem_idx: 0,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }
            _ => unreachable!("non-BTreeMap/BTreeSet plan routed to exec_btree_map_set_raw"),
        }
    }
}
