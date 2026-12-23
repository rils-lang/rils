//! Link-time raw plans and execution for `HashMap<K, V>` and `HashSet<T>`.

use std::{ptr, rc::Rc};

use crate::{
    image::{
        BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
        borrow::VmStrRef,
        containers::{
            ContainerBorrowLease, RawCollectionCell, RawCollectionData, VmCollection,
            VmCollectionKind, VmCursor, VmCursorState,
            hash_table::RawHashTable,
            key_ops::{self, CloneDispatch, EqDispatch, HashDispatch},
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

pub(super) fn link_hash_map(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    match member_name {
        "insert" if args.len() == 3 => {
            let info = ref_to_map(args[0], true, VmCollectionKind::HashMap, layouts)?;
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
            Some(MapSetPlan::HashMapInsert {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                key_size: key_layout.size,
                val_size: val_layout.size,
                opt_item_offset: item_offset,
                check_key_refs: key_layout.contains_refs(),
                check_val_refs: val_layout.contains_refs(),
                key_is_string: matches!(key_layout.kind, VmLayoutKind::String),
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "get_cloned" if args.len() == 2 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::HashMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != info.val_layout {
                return None;
            }
            Some(MapSetPlan::HashMapGetCloned {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                opt_item_offset: item_offset,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                clone_val: CloneDispatch::resolve(info.val_layout, layouts, module),
                fallback_import,
            })
        }
        "contains_key" if args.len() == 2 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::HashMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(MapSetPlan::HashMapContainsKey {
                key_offset: info.key_offset,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "remove" if args.len() == 2 => {
            let info = ref_to_map(args[0], true, VmCollectionKind::HashMap, layouts)?;
            let str_ref_key = match_query_key(args[1], info.key_layout, layouts)?;
            let VmLayoutKind::Option { item, item_offset } = layouts.get(dst.layout_id).kind else {
                return None;
            };
            if item != info.val_layout {
                return None;
            }
            Some(MapSetPlan::HashMapRemove {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                key_layout: info.key_layout,
                key_needs_drop: layouts.get(info.key_layout).needs_drop(),
                val_size: layouts.get(info.val_layout).size,
                entry_size: layouts.get(info.entry_layout).size,
                opt_item_offset: item_offset,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "iter" | "iter_mut" if args.len() == 1 => {
            let mutable = member_name == "iter_mut";
            let info = ref_to_map(args[0], mutable, VmCollectionKind::HashMap, layouts)?;
            let (dst_ref0_offset, dst_ref1_offset) = map_iter_dst_ref_offsets(dst, layouts)?;
            Some(MapSetPlan::HashMapIter {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                mutable,
                fallback_import,
            })
        }
        "into_iter" if args.len() == 1 => {
            map_layout_info(args[0].layout_id, VmCollectionKind::HashMap, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            )
            .then_some(MapSetPlan::HashMapIntoIter)
        }
        _ => None,
    }
}

pub(super) fn link_hash_set(
    member_name: &str,
    dst: SlotRef,
    args: &[SlotRef],
    layouts: &LayoutTable,
    module: &BytecodeModule,
    fallback_import: u32,
) -> Option<MapSetPlan> {
    match member_name {
        "insert" if args.len() == 2 => {
            let elem = ref_to_set(args[0], true, VmCollectionKind::HashSet, layouts)?;
            if args[1].layout_id != elem
                || !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool)
            {
                return None;
            }
            let elem_layout = layouts.get(elem);
            Some(MapSetPlan::HashSetInsert {
                check_refs: elem_layout.contains_refs(),
                key_is_string: matches!(elem_layout.kind, VmLayoutKind::String),
                hash: HashDispatch::resolve(elem, layouts, module),
                eq: EqDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "contains" if args.len() == 2 => {
            let elem = ref_to_set(args[0], false, VmCollectionKind::HashSet, layouts)?;
            let str_ref_key = match_query_key(args[1], elem, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            Some(MapSetPlan::HashSetContains {
                str_ref_key,
                hash: HashDispatch::resolve(elem, layouts, module),
                eq: EqDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "remove" if args.len() == 2 => {
            let elem = ref_to_set(args[0], true, VmCollectionKind::HashSet, layouts)?;
            let str_ref_key = match_query_key(args[1], elem, layouts)?;
            if !matches!(layouts.get(dst.layout_id).kind, VmLayoutKind::Bool) {
                return None;
            }
            let elem_layout = layouts.get(elem);
            Some(MapSetPlan::HashSetRemove {
                entry_layout: elem,
                entry_needs_drop: elem_layout.needs_drop(),
                entry_size: elem_layout.size,
                str_ref_key,
                hash: HashDispatch::resolve(elem, layouts, module),
                eq: EqDispatch::resolve(elem, layouts, module),
                fallback_import,
            })
        }
        "iter" if args.len() == 1 => {
            ref_to_set(args[0], false, VmCollectionKind::HashSet, layouts)?;
            matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            )
            .then_some(MapSetPlan::HashSetIter { fallback_import })
        }
        "into_iter" if args.len() == 1 => {
            if matches!(
                layouts.get(args[0].layout_id).kind,
                VmLayoutKind::VmCollection {
                    kind: VmCollectionKind::HashSet,
                    ..
                }
            ) && matches!(
                layouts.get(dst.layout_id).kind,
                VmLayoutKind::VmCursor { .. }
            ) {
                Some(MapSetPlan::HashSetIntoIter)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[inline(always)]
unsafe fn hash_lookup_builtin(
    table: &RawHashTable,
    key_ptr: *const u8,
    key_offset: u32,
    hash: &HashDispatch,
    eq: &EqDispatch,
) -> (u64, Option<usize>) {
    let koff = key_offset as usize;
    match (hash, eq) {
        (HashDispatch::Int(IntegerType::I32), EqDispatch::Int(IntegerType::I32)) => {
            let k = unsafe { ptr::read(key_ptr.cast::<i32>()) };
            let h = key_ops::hash_i32(k);
            (h, unsafe { table.find_slot_i32(h, k, koff) })
        }
        (HashDispatch::Int(IntegerType::I64), EqDispatch::Int(IntegerType::I64)) => {
            let k = unsafe { ptr::read(key_ptr.cast::<i64>()) };
            let h = key_ops::hash_i64(k);
            (h, unsafe { table.find_slot_i64(h, k, koff) })
        }
        (HashDispatch::Int(IntegerType::Usize), EqDispatch::Int(IntegerType::Usize)) => {
            let k = unsafe { ptr::read(key_ptr.cast::<usize>()) };
            let h = key_ops::hash_usize(k);
            (h, unsafe { table.find_slot_usize(h, k, koff) })
        }
        (HashDispatch::String, EqDispatch::String) => {
            let s = unsafe { (*key_ptr.cast::<VmString>()).as_str() };
            let h = key_ops::hash_str_bytes(s);
            (h, unsafe { table.find_slot_str(h, s, koff) })
        }
        _ => {
            let h = unsafe { hash.hash_builtin(key_ptr) };
            let slot = table
                .find_slot::<std::convert::Infallible>(h, |slot| {
                    let kp = unsafe { table.entries.elem_ptr(slot).add(koff) };
                    Ok(unsafe { eq.eq_builtin(kp, key_ptr) })
                })
                .unwrap();
            (h, slot)
        }
    }
}

#[inline(always)]
unsafe fn ensure_hash_indexed_builtin(
    cell: &RawCollectionCell,
    key_offset: u32,
    hash: &HashDispatch,
) {
    let data = unsafe { &mut *cell.data.get() };
    let table = match data {
        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
        _ => unreachable!(),
    };
    if !table.indexed && !table.entries.is_empty() {
        let len = table.entries.len();
        let mut hashes = Vec::with_capacity(len);
        for i in 0..len {
            let kp = unsafe { table.entries.elem_ptr(i).add(key_offset as usize) };
            hashes.push(unsafe { hash.hash_builtin(kp) });
        }
        table.publish_hashes(hashes);
    }
}

impl VirtualMachine<'_> {
    /// Ensures a `RawHashTable` imported from `Value::Dynamic` has its bucket index built.
    unsafe fn ensure_hash_indexed(
        &mut self,
        cell: &Rc<RawCollectionCell>,
        key_offset: u32,
        hash: &HashDispatch,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let (needs_index, len) = {
            let data = unsafe { &*cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            (
                !table.indexed && !table.entries.is_empty(),
                table.entries.len(),
            )
        };
        if !needs_index {
            return Ok(());
        }
        let mut hashes = Vec::with_capacity(len);
        if hash.is_builtin() {
            let data = unsafe { &mut *cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            for i in 0..len {
                let kp = unsafe { table.entries.elem_ptr(i).add(key_offset as usize) };
                hashes.push(unsafe { hash.hash_builtin(kp) });
            }
            table.publish_hashes(hashes);
        } else {
            {
                let _guard = IterBorrowGuard::acquire(cell, span)?;
                for i in 0..len {
                    let kp = {
                        let data = unsafe { &*cell.data.get() };
                        let table = match data {
                            RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                            _ => unreachable!(),
                        };
                        unsafe { table.entries.elem_ptr(i).add(key_offset as usize) }
                    };
                    hashes.push(unsafe { hash.hash_vm(self, kp, span)? });
                }
            }
            let data = unsafe { &mut *cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            table.publish_hashes(hashes);
        }
        Ok(())
    }

    /// Computes `(hash, Option<slot>)` for `key_ptr` inside a `HashMap`/`HashSet`.
    #[inline]
    pub(in crate::image) unsafe fn hash_lookup(
        &mut self,
        cell: &Rc<RawCollectionCell>,
        key_ptr: *const u8,
        key_offset: u32,
        hash: &HashDispatch,
        eq: &EqDispatch,
        span: Span,
    ) -> Result<(u64, Option<usize>), BytecodeError> {
        unsafe { self.ensure_hash_indexed(cell, key_offset, hash, span)? };
        if hash.is_builtin() && eq.is_builtin() {
            let data = unsafe { &*cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            return Ok(unsafe { hash_lookup_builtin(table, key_ptr, key_offset, hash, eq) });
        }
        let _guard = IterBorrowGuard::acquire(cell, span)?;
        let h = unsafe { hash.hash_vm(self, key_ptr, span)? };
        let mut candidates = Vec::new();
        {
            let data = unsafe { &*cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            table.collect_candidates(h, &mut candidates);
        }
        for slot in candidates {
            let kp = {
                let data = unsafe { &*cell.data.get() };
                let table = match data {
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                    _ => unreachable!(),
                };
                unsafe { table.entries.elem_ptr(slot).add(key_offset as usize) }
            };
            if unsafe { eq.eq_vm(self, kp, key_ptr, span)? } {
                return Ok((h, Some(slot)));
            }
        }
        Ok((h, None))
    }

    /// Zero-allocation `&str` lookup inside a `String`-keyed `HashMap`/`HashSet`.
    #[inline(always)]
    pub(in crate::image) unsafe fn hash_lookup_str_cell(
        cell: &RawCollectionCell,
        query: &str,
        key_offset: u32,
        hash: &HashDispatch,
    ) -> (u64, Option<usize>) {
        unsafe { ensure_hash_indexed_builtin(cell, key_offset, hash) };
        let h = key_ops::hash_str_bytes(query);
        let data = unsafe { &*cell.data.get() };
        let table = match data {
            RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
            _ => unreachable!(),
        };
        let slot = unsafe { table.find_slot_str(h, query, key_offset as usize) };
        (h, slot)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn exec_hash_map_set_raw(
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
            // --- HashMap<K, V> ---
            MapSetPlan::HashMapInsert {
                key_offset,
                val_offset,
                key_size,
                val_size,
                opt_item_offset,
                check_key_refs,
                check_val_refs,
                key_is_string,
                hash,
                eq,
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
                let (h, existing, _keep_cell) = if hash.is_builtin() && eq.is_builtin() {
                    let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                    unsafe { ensure_hash_indexed_builtin(cell, *key_offset, hash) };
                    let RawCollectionData::HashMap(table) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    let (h, existing) =
                        unsafe { hash_lookup_builtin(table, key_ptr, *key_offset, hash, eq) };
                    (h, existing, None)
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    let lookup =
                        unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) };
                    match lookup {
                        Ok((h, existing)) => (h, existing, Some(cell)),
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
                let RawCollectionData::HashMap(table) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                if let Some(slot) = existing {
                    let entry_val =
                        unsafe { table.entries.elem_ptr(slot).add(*val_offset as usize) };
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
                    // Retain existing key in the map, drop incoming duplicate key.
                    if *key_is_string {
                        self.drop_vm_string_slot(base, args[1]);
                    } else if args[1].drop_bit_len > 0 {
                        self.exec_drop_register(base, args[1]);
                    }
                } else {
                    unsafe {
                        let entry_dst = table.entries.push_uninit();
                        if *key_size > 0 {
                            ptr::copy_nonoverlapping(
                                key_ptr,
                                entry_dst.add(*key_offset as usize),
                                *key_size as usize,
                            );
                        }
                        if *val_size > 0 {
                            ptr::copy_nonoverlapping(
                                val_ptr,
                                entry_dst.add(*val_offset as usize),
                                *val_size as usize,
                            );
                        }
                        table.insert_hash_for_last(h);
                        clear_slot_bits(base, args[1]);
                        clear_slot_bits(base, args[2]);
                        *dst_ptr = 0u8;
                    }
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            MapSetPlan::HashMapGetCloned {
                key_offset,
                val_offset,
                opt_item_offset,
                str_ref_key,
                hash,
                eq,
                clone_val,
                fallback_import,
            } => {
                let Some((_, map_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, false, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let all_builtin = hash.is_builtin() && eq.is_builtin() && clone_val.is_builtin();
                let res = if all_builtin {
                    let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                    let slot = if *str_ref_key {
                        let s_ref =
                            unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                        unsafe {
                            Self::hash_lookup_str_cell(cell, s_ref.as_str(), *key_offset, hash).1
                        }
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
                        unsafe { ensure_hash_indexed_builtin(cell, *key_offset, hash) };
                        let RawCollectionData::HashMap(table) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        unsafe { hash_lookup_builtin(table, key_ptr, *key_offset, hash, eq).1 }
                    };
                    match slot {
                        Some(slot) => {
                            let val_ptr = {
                                let RawCollectionData::HashMap(t) = (unsafe { &*cell.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { t.entries.elem_ptr(slot).add(*val_offset as usize) }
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
                        }
                        None => Ok(false),
                    }
                } else {
                    let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                    let lookup = if *str_ref_key {
                        let s_ref =
                            unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                        Ok(unsafe {
                            Self::hash_lookup_str_cell(&cell, s_ref.as_str(), *key_offset, hash)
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
                        unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) }
                    };
                    lookup.and_then(|(_, slot)| match slot {
                        Some(slot) => {
                            let val_ptr = {
                                let RawCollectionData::HashMap(t) = (unsafe { &*cell.data.get() })
                                else {
                                    unreachable!()
                                };
                                unsafe { t.entries.elem_ptr(slot).add(*val_offset as usize) }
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
                        }
                        None => Ok(false),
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
            MapSetPlan::HashMapContainsKey {
                key_offset,
                str_ref_key,
                hash,
                eq,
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
                    Ok(unsafe {
                        Self::hash_lookup_str_cell(cell, s_ref.as_str(), *key_offset, hash)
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
                    if hash.is_builtin() && eq.is_builtin() {
                        let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                        unsafe { ensure_hash_indexed_builtin(cell, *key_offset, hash) };
                        let RawCollectionData::HashMap(table) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        Ok(unsafe { hash_lookup_builtin(table, key_ptr, *key_offset, hash, eq) })
                    } else {
                        let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                        unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) }
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                let (_, slot) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), slot.is_some()) };
                Ok(())
            }
            MapSetPlan::HashMapRemove {
                key_offset,
                val_offset,
                key_layout,
                key_needs_drop,
                val_size,
                entry_size,
                opt_item_offset,
                str_ref_key,
                hash,
                eq,
                fallback_import,
            } => {
                let Some((_, map_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let (slot, _keep_cell) = if *str_ref_key {
                    let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    (
                        unsafe {
                            Self::hash_lookup_str_cell(cell, s_ref.as_str(), *key_offset, hash).1
                        },
                        None,
                    )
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
                    if hash.is_builtin() && eq.is_builtin() {
                        let cell = unsafe { &*map_target.cast::<VmCollection>() }.cell();
                        unsafe { ensure_hash_indexed_builtin(cell, *key_offset, hash) };
                        let RawCollectionData::HashMap(table) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        (
                            unsafe { hash_lookup_builtin(table, key_ptr, *key_offset, hash, eq).1 },
                            None,
                        )
                    } else {
                        let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                        match unsafe {
                            self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span)
                        } {
                            Ok((_, slot)) => (slot, Some(cell)),
                            Err(err) => {
                                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                                return Err(err);
                            }
                        }
                    }
                };
                let Some(slot) = slot else {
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
                };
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
                let RawCollectionData::HashMap(table) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                unsafe {
                    table.swap_remove_entry(slot, tmp_ptr);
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
            MapSetPlan::HashMapIter {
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
                let cursor = VmCursor::new(VmCursorState::MapBorrow {
                    lease: lease?,
                    index: 0,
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
            MapSetPlan::HashMapIntoIter | MapSetPlan::HashSetIntoIter => {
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

            // --- HashSet<T> ---
            MapSetPlan::HashSetInsert {
                check_refs,
                key_is_string,
                hash,
                eq,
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
                let (h, existing, _keep_cell) = if hash.is_builtin() && eq.is_builtin() {
                    let cell = unsafe { &*target.cast::<VmCollection>() }.cell();
                    unsafe { ensure_hash_indexed_builtin(cell, 0, hash) };
                    let RawCollectionData::HashSet(table) = (unsafe { &*cell.data.get() }) else {
                        unreachable!()
                    };
                    let (h, existing) = unsafe { hash_lookup_builtin(table, val_ptr, 0, hash, eq) };
                    (h, existing, None)
                } else {
                    let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                    match unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) } {
                        Ok((h, existing)) => (h, existing, Some(cell)),
                        Err(err) => {
                            self.drop_vm_ref_slot(base, args[0], direct_arg0);
                            self.exec_drop_register(base, args[1]);
                            return Err(err);
                        }
                    }
                };
                if existing.is_some() {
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
                let RawCollectionData::HashSet(table) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                unsafe {
                    table.entries.push_raw(val_ptr);
                    table.insert_hash_for_last(h);
                    clear_slot_bits(base, args[1]);
                }
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), true) };
                Ok(())
            }
            MapSetPlan::HashSetContains {
                str_ref_key,
                hash,
                eq,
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
                    Ok(unsafe { Self::hash_lookup_str_cell(cell, s_ref.as_str(), 0, hash) })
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
                    if hash.is_builtin() && eq.is_builtin() {
                        let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                        unsafe { ensure_hash_indexed_builtin(cell, 0, hash) };
                        let RawCollectionData::HashSet(table) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        Ok(unsafe { hash_lookup_builtin(table, val_ptr, 0, hash, eq) })
                    } else {
                        let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                        unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) }
                    }
                };
                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                if *str_ref_key {
                    self.drop_str_ref_slot(base, args[1]);
                } else {
                    self.drop_vm_ref_slot(base, args[1], direct_arg1);
                }
                let (_, slot) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), slot.is_some()) };
                Ok(())
            }
            MapSetPlan::HashSetRemove {
                entry_layout,
                entry_needs_drop,
                entry_size,
                str_ref_key,
                hash,
                eq,
                fallback_import,
            } => {
                let Some((_, set_target)) =
                    self.resolve_direct_ref(base, frame_depth, args[0], direct_arg0, true, span)?
                else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let (slot, _keep_cell) = if *str_ref_key {
                    let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    (
                        unsafe { Self::hash_lookup_str_cell(cell, s_ref.as_str(), 0, hash).1 },
                        None,
                    )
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
                    if hash.is_builtin() && eq.is_builtin() {
                        let cell = unsafe { &*set_target.cast::<VmCollection>() }.cell();
                        unsafe { ensure_hash_indexed_builtin(cell, 0, hash) };
                        let RawCollectionData::HashSet(table) = (unsafe { &*cell.data.get() })
                        else {
                            unreachable!()
                        };
                        (
                            unsafe { hash_lookup_builtin(table, val_ptr, 0, hash, eq).1 },
                            None,
                        )
                    } else {
                        let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                        match unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) } {
                            Ok((_, slot)) => (slot, Some(cell)),
                            Err(err) => {
                                self.drop_vm_ref_slot(base, args[0], direct_arg0);
                                self.drop_vm_ref_slot(base, args[1], direct_arg1);
                                return Err(err);
                            }
                        }
                    }
                };
                let Some(slot) = slot else {
                    self.drop_vm_ref_slot(base, args[0], direct_arg0);
                    if *str_ref_key {
                        self.drop_str_ref_slot(base, args[1]);
                    } else {
                        self.drop_vm_ref_slot(base, args[1], direct_arg1);
                    }
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                    return Ok(());
                };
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
                let RawCollectionData::HashSet(table) = (unsafe { &mut *cell.data.get() }) else {
                    unreachable!()
                };
                unsafe {
                    table.swap_remove_entry(slot, tmp_ptr);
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
            MapSetPlan::HashSetIter { fallback_import } => {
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
                let cursor = VmCursor::new(VmCursorState::SeqBorrow {
                    lease: lease?,
                    index: 0,
                    mutable: false,
                });
                unsafe {
                    ptr::write(dst_ptr.cast::<VmCursor>(), cursor);
                    self.mark_slot_init(base, dst);
                }
                Ok(())
            }

            _ => unreachable!("non-HashMap/HashSet plan routed to exec_hash_map_set_raw"),
        }
    }
}
