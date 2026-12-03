//! Link-time raw plans and execution for `HashMap<K, V>` and `HashSet<T>`.

use std::{ptr, rc::Rc};

use crate::image::{
    BytecodeError, BytecodeModule, LayoutTable, Span, VirtualMachine, VmLayoutKind, VmString,
    borrow::VmStrRef,
    containers::{
        ContainerBorrowLease, RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind,
        VmCursor, VmCursorState,
        key_ops::{self, CloneDispatch, EqDispatch, HashDispatch},
    },
    raw_native::collections::{IterBorrowGuard, extract_root_header},
    raw_ops,
    vm_op::SlotRef,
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
            Some(MapSetPlan::HashMapInsert {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                key_size: layouts.get(info.key_layout).size,
                val_size: layouts.get(info.val_layout).size,
                opt_item_offset: item_offset,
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
                val_size: layouts.get(info.val_layout).size,
                entry_size: layouts.get(info.entry_layout).size,
                opt_item_offset: item_offset,
                str_ref_key,
                hash: HashDispatch::resolve(info.key_layout, layouts, module),
                eq: EqDispatch::resolve(info.key_layout, layouts, module),
                fallback_import,
            })
        }
        "iter" if args.len() == 1 => {
            let info = ref_to_map(args[0], false, VmCollectionKind::HashMap, layouts)?;
            let (dst_ref0_offset, dst_ref1_offset) = map_iter_dst_ref_offsets(dst, layouts)?;
            Some(MapSetPlan::HashMapIter {
                key_offset: info.key_offset,
                val_offset: info.val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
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
            Some(MapSetPlan::HashSetInsert {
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
            Some(MapSetPlan::HashSetRemove {
                entry_layout: elem,
                entry_size: layouts.get(elem).size,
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
    unsafe fn hash_lookup(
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
            let h = unsafe { hash.hash_builtin(key_ptr) };
            let data = unsafe { &*cell.data.get() };
            let table = match data {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            let slot = table
                .find_slot::<std::convert::Infallible>(h, |slot| {
                    let kp = unsafe { table.entries.elem_ptr(slot).add(key_offset as usize) };
                    Ok(unsafe { eq.eq_builtin(kp, key_ptr) })
                })
                .unwrap();
            return Ok((h, slot));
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
    #[inline]
    unsafe fn hash_lookup_str(
        &mut self,
        cell: &Rc<RawCollectionCell>,
        query: &str,
        key_offset: u32,
        hash: &HashDispatch,
        span: Span,
    ) -> Result<(u64, Option<usize>), BytecodeError> {
        unsafe { self.ensure_hash_indexed(cell, key_offset, hash, span)? };
        let h = key_ops::hash_str_bytes(query);
        let data = unsafe { &*cell.data.get() };
        let table = match data {
            RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
            _ => unreachable!(),
        };
        let slot = table
            .find_slot::<std::convert::Infallible>(h, |slot| {
                let kp = unsafe { table.entries.elem_ptr(slot).add(key_offset as usize) };
                Ok(unsafe { (*kp.cast::<VmString>()).as_str() == query })
            })
            .unwrap();
        Ok((h, slot))
    }

    pub(super) fn exec_hash_map_set_raw(
        &mut self,
        base: *mut u8,
        dst: SlotRef,
        plan: &MapSetPlan,
        args: &[SlotRef],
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
                hash,
                eq,
                fallback_import,
            } => {
                let Some((vm_ref, target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let key_ptr = unsafe { base.add(args[1].byte_offset as usize) };
                let val_ptr = unsafe { base.add(args[2].byte_offset as usize) };
                let target_depth = unsafe { vm_ref.frame_depth() };
                if let Err(msg) = unsafe {
                    raw_ops::check_no_ref_escape(
                        key_ptr,
                        args[1].layout_id,
                        target_depth,
                        self.layouts(),
                    )
                    .and_then(|()| {
                        raw_ops::check_no_ref_escape(
                            val_ptr,
                            args[2].layout_id,
                            target_depth,
                            self.layouts(),
                        )
                    })
                } {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    self.exec_drop_register(base, args[2]);
                    return Err(BytecodeError::new(msg, span));
                }
                let cell = Rc::clone(unsafe { &*target.cast::<VmCollection>() }.cell());
                let lookup =
                    unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) };
                let (h, existing) = match lookup {
                    Ok(pair) => pair,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        self.exec_drop_register(base, args[2]);
                        return Err(err);
                    }
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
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
                    self.exec_drop_register(base, args[1]);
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
                self.exec_drop_register(base, args[0]);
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
                let Some((_, map_target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                let lookup = if *str_ref_key {
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    unsafe { self.hash_lookup_str(&cell, s_ref.as_str(), *key_offset, hash, span) }
                } else {
                    let Some((_, key_ptr)) = self.deref_direct_ref(base, args[1]) else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) }
                };
                let res = lookup.and_then(|(_, slot)| match slot {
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
                });
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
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
                let Some((_, map_target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                let res = if *str_ref_key {
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    unsafe { self.hash_lookup_str(&cell, s_ref.as_str(), *key_offset, hash, span) }
                } else {
                    let Some((_, key_ptr)) = self.deref_direct_ref(base, args[1]) else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) }
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                let (_, slot) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), slot.is_some()) };
                Ok(())
            }
            MapSetPlan::HashMapRemove {
                key_offset,
                val_offset,
                key_layout,
                val_size,
                entry_size,
                opt_item_offset,
                str_ref_key,
                hash,
                eq,
                fallback_import,
            } => {
                let Some((vm_ref, map_target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let cell = Rc::clone(unsafe { &*map_target.cast::<VmCollection>() }.cell());
                let lookup = if *str_ref_key {
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    unsafe { self.hash_lookup_str(&cell, s_ref.as_str(), *key_offset, hash, span) }
                } else {
                    let Some((_, key_ptr)) = self.deref_direct_ref(base, args[1]) else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    unsafe { self.hash_lookup(&cell, key_ptr, *key_offset, hash, eq, span) }
                };
                let (_, slot) = match lookup {
                    Ok(pair) => pair,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        return Err(err);
                    }
                };
                let Some(slot) = slot else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe {
                        *dst_ptr = 0u8;
                        self.mark_slot_init(base, dst);
                    }
                    return Ok(());
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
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
                    raw_ops::drop_fully_initialized(
                        tmp_ptr.add(*key_offset as usize),
                        *key_layout,
                        self.layouts(),
                    );
                    *dst_ptr = 1u8;
                    if *val_size > 0 {
                        ptr::copy_nonoverlapping(
                            tmp_ptr.add(*val_offset as usize),
                            dst_ptr.add(*opt_item_offset as usize),
                            *val_size as usize,
                        );
                    }
                }
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                unsafe { self.mark_slot_init(base, dst) };
                Ok(())
            }
            MapSetPlan::HashMapIter {
                key_offset,
                val_offset,
                dst_ref0_offset,
                dst_ref1_offset,
                fallback_import,
            } => {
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
                let cursor = VmCursor::new(VmCursorState::MapBorrow {
                    lease: lease?,
                    index: 0,
                    key_offset: *key_offset,
                    val_offset: *val_offset,
                    dst_ref0_offset: *dst_ref0_offset,
                    dst_ref1_offset: *dst_ref1_offset,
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
                hash,
                eq,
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
                let lookup = unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) };
                let (h, existing) = match lookup {
                    Ok(pair) => pair,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        return Err(err);
                    }
                };
                if existing.is_some() {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                    return Ok(());
                }
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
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
                self.exec_drop_register(base, args[0]);
                unsafe { ptr::write(dst_ptr.cast::<bool>(), true) };
                Ok(())
            }
            MapSetPlan::HashSetContains {
                str_ref_key,
                hash,
                eq,
                fallback_import,
            } => {
                let Some((_, set_target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                let res = if *str_ref_key {
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    unsafe { self.hash_lookup_str(&cell, s_ref.as_str(), 0, hash, span) }
                } else {
                    let Some((_, val_ptr)) = self.deref_direct_ref(base, args[1]) else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) }
                };
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
                let (_, slot) = res?;
                unsafe { ptr::write(dst_ptr.cast::<bool>(), slot.is_some()) };
                Ok(())
            }
            MapSetPlan::HashSetRemove {
                entry_layout,
                entry_size,
                str_ref_key,
                hash,
                eq,
                fallback_import,
            } => {
                let Some((vm_ref, set_target)) = self.deref_direct_ref(base, args[0]) else {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                };
                if !vm_ref.is_mutable() {
                    return self.exec_call_native(base, dst, *fallback_import, args, span);
                }
                let cell = Rc::clone(unsafe { &*set_target.cast::<VmCollection>() }.cell());
                let lookup = if *str_ref_key {
                    let s_ref =
                        unsafe { *base.add(args[1].byte_offset as usize).cast::<VmStrRef>() };
                    unsafe { self.hash_lookup_str(&cell, s_ref.as_str(), 0, hash, span) }
                } else {
                    let Some((_, val_ptr)) = self.deref_direct_ref(base, args[1]) else {
                        return self.exec_call_native(base, dst, *fallback_import, args, span);
                    };
                    unsafe { self.hash_lookup(&cell, val_ptr, 0, hash, eq, span) }
                };
                let (_, slot) = match lookup {
                    Ok(pair) => pair,
                    Err(err) => {
                        self.exec_drop_register(base, args[0]);
                        self.exec_drop_register(base, args[1]);
                        return Err(err);
                    }
                };
                let Some(slot) = slot else {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
                    unsafe { ptr::write(dst_ptr.cast::<bool>(), false) };
                    return Ok(());
                };
                if let Err(msg) = cell.check_structural_mutation() {
                    self.exec_drop_register(base, args[0]);
                    self.exec_drop_register(base, args[1]);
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
                    raw_ops::drop_fully_initialized(tmp_ptr, *entry_layout, self.layouts());
                }
                self.exec_drop_register(base, args[0]);
                self.exec_drop_register(base, args[1]);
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
