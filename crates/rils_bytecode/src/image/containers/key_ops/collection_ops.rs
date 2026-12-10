//! Zero-`Value` collection cloning and equality helpers for `CloneDispatch` and `EqDispatch`.

use std::{ptr, rc::Rc};

use rils_native::LayoutId;

use crate::image::{
    BytecodeError, Span, VirtualMachine,
    containers::{
        RawCollectionCell, RawCollectionData, VmCollection, VmCollectionKind,
        hash_table::RawHashTable, ordered_buf::RawOrderedTable, raw_buf::RawBuf,
    },
    raw_native::collections::IterBorrowGuard,
};

use super::{CloneDispatch, EqDispatch, HashDispatch};

/// Clones any supported `VmCollection` (`Vec`, `BinaryHeap`, `HashMap`, `HashSet`, `BTreeMap`, `BTreeSet`)
/// into uninitialized `dst` with unwind-safe partial drop on callback failure.
pub(super) unsafe fn clone_collection_raw(
    kind: VmCollectionKind,
    entry_layout: LayoutId,
    elem: &CloneDispatch,
    vm: &mut VirtualMachine<'_>,
    src: *const u8,
    dst: *mut u8,
    span: Span,
) -> Result<(), BytecodeError> {
    let src_cell = Rc::clone(unsafe { &*src.cast::<VmCollection>() }.cell());
    let _guard = IterBorrowGuard::acquire(&src_cell, span)?;
    let data = match kind {
        VmCollectionKind::Vec
        | VmCollectionKind::BinaryHeap
        | VmCollectionKind::HashMap
        | VmCollectionKind::HashSet => {
            let len = unsafe { &*src_cell.data.get() }.len();
            let mut dst_buf = RawBuf::try_with_capacity(entry_layout, vm.layouts(), len)
                .map_err(|msg| BytecodeError::new(msg, span))?;
            for index in 0..len {
                let src_elem = {
                    let raw = unsafe { &*src_cell.data.get() };
                    let buf = match raw {
                        RawCollectionData::Vec(b) | RawCollectionData::Heap(b) => b,
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => &t.entries,
                        _ => unreachable!("unexpected backing for sequence/hash collection clone"),
                    };
                    unsafe { buf.elem_ptr(index) }
                };
                let dst_elem = unsafe { dst_buf.elem_ptr(index) };
                if let Err(err) = unsafe { elem.clone_raw(vm, src_elem, dst_elem, span) } {
                    unsafe { dst_buf.drop_all(vm.layouts()) };
                    return Err(err);
                }
                unsafe { dst_buf.set_len(index + 1) };
            }
            match kind {
                VmCollectionKind::Vec => RawCollectionData::Vec(dst_buf),
                VmCollectionKind::BinaryHeap => RawCollectionData::Heap(dst_buf),
                VmCollectionKind::HashMap => {
                    RawCollectionData::HashMap(RawHashTable::from_unindexed_entries(dst_buf))
                }
                VmCollectionKind::HashSet => {
                    RawCollectionData::HashSet(RawHashTable::from_unindexed_entries(dst_buf))
                }
                _ => unreachable!(),
            }
        }
        VmCollectionKind::BTreeMap | VmCollectionKind::BTreeSet => {
            let chunk_lens: Vec<usize> = {
                let raw = unsafe { &*src_cell.data.get() };
                let ordered = match raw {
                    RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                    _ => unreachable!("unexpected backing for ordered collection clone"),
                };
                ordered.chunks.iter().map(RawBuf::len).collect()
            };
            let mut dst_chunks: Vec<RawBuf> = Vec::with_capacity(chunk_lens.len());
            let mut total_len = 0usize;
            for (ci, chunk_len) in chunk_lens.into_iter().enumerate() {
                let mut dst_chunk =
                    match RawBuf::try_with_capacity(entry_layout, vm.layouts(), chunk_len) {
                        Ok(buf) => buf,
                        Err(msg) => {
                            for mut c in dst_chunks {
                                unsafe { c.drop_all(vm.layouts()) };
                            }
                            return Err(BytecodeError::new(msg, span));
                        }
                    };
                for ei in 0..chunk_len {
                    let src_elem = {
                        let raw = unsafe { &*src_cell.data.get() };
                        let ordered = match raw {
                            RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                            _ => unreachable!(),
                        };
                        unsafe { ordered.chunks[ci].elem_ptr(ei) }
                    };
                    let dst_elem = unsafe { dst_chunk.elem_ptr(ei) };
                    if let Err(err) = unsafe { elem.clone_raw(vm, src_elem, dst_elem, span) } {
                        unsafe { dst_chunk.drop_all(vm.layouts()) };
                        for mut c in dst_chunks {
                            unsafe { c.drop_all(vm.layouts()) };
                        }
                        return Err(err);
                    }
                    unsafe { dst_chunk.set_len(ei + 1) };
                }
                total_len += chunk_len;
                dst_chunks.push(dst_chunk);
            }
            let table = RawOrderedTable {
                chunks: dst_chunks,
                total_len,
                entry_layout,
            };
            match kind {
                VmCollectionKind::BTreeMap => RawCollectionData::BTreeMap(table),
                VmCollectionKind::BTreeSet => RawCollectionData::BTreeSet(table),
                _ => unreachable!(),
            }
        }
        VmCollectionKind::VecDeque => {
            unreachable!("VecDeque clone is not dispatched through CloneDispatch::Collection")
        }
    };
    let col = VmCollection(RawCollectionCell::new(
        data,
        Rc::clone(&vm.linked.layout_table),
    ));
    unsafe { ptr::write(dst.cast::<VmCollection>(), col) };
    Ok(())
}

#[inline]
fn next_ordered_ptr(
    ordered: &RawOrderedTable,
    chunk_idx: &mut usize,
    elem_idx: &mut usize,
) -> Option<*const u8> {
    while *chunk_idx < ordered.chunks.len() && *elem_idx >= ordered.chunks[*chunk_idx].len() {
        *chunk_idx += 1;
        *elem_idx = 0;
    }
    let chunk = ordered.chunks.get(*chunk_idx)?;
    let ptr = unsafe { chunk.elem_ptr(*elem_idx) };
    *elem_idx += 1;
    Some(ptr)
}

/// Lockstep sorted comparison for built-in `BTreeMap` / `BTreeSet` elements (independent of chunk boundaries).
pub(super) unsafe fn eq_ordered_builtin(item: &EqDispatch, a: *const u8, b: *const u8) -> bool {
    let ca = unsafe { &*a.cast::<VmCollection>() };
    let cb = unsafe { &*b.cast::<VmCollection>() };
    let oa = match unsafe { &*ca.cell().data.get() } {
        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
        _ => unreachable!("expected BTreeMap/BTreeSet backing in EqDispatch::OrderedCollection"),
    };
    let ob = match unsafe { &*cb.cell().data.get() } {
        RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
        _ => unreachable!("expected BTreeMap/BTreeSet backing in EqDispatch::OrderedCollection"),
    };
    if oa.len() != ob.len() {
        return false;
    }
    let (mut ca_idx, mut ea_idx) = (0usize, 0usize);
    let (mut cb_idx, mut eb_idx) = (0usize, 0usize);
    while let (Some(pa), Some(pb)) = (
        next_ordered_ptr(oa, &mut ca_idx, &mut ea_idx),
        next_ordered_ptr(ob, &mut cb_idx, &mut eb_idx),
    ) {
        if !unsafe { item.eq_builtin(pa, pb) } {
            return false;
        }
    }
    true
}

/// Reentrant-safe lockstep sorted comparison for `BTreeMap` / `BTreeSet` with script callbacks.
pub(super) unsafe fn eq_ordered_vm(
    item: &EqDispatch,
    vm: &mut VirtualMachine<'_>,
    a: *const u8,
    b: *const u8,
    span: Span,
) -> Result<bool, BytecodeError> {
    let cell_a = Rc::clone(unsafe { &*a.cast::<VmCollection>() }.cell());
    let cell_b = Rc::clone(unsafe { &*b.cast::<VmCollection>() }.cell());
    let len_a = unsafe { &*cell_a.data.get() }.len();
    let len_b = unsafe { &*cell_b.data.get() }.len();
    if len_a != len_b {
        return Ok(false);
    }
    let _ga = IterBorrowGuard::acquire(&cell_a, span)?;
    let _gb = IterBorrowGuard::acquire(&cell_b, span)?;
    let (mut ca_idx, mut ea_idx) = (0usize, 0usize);
    let (mut cb_idx, mut eb_idx) = (0usize, 0usize);
    for _ in 0..len_a {
        let pa = {
            let oa = match unsafe { &*cell_a.data.get() } {
                RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                _ => unreachable!(),
            };
            next_ordered_ptr(oa, &mut ca_idx, &mut ea_idx).expect("ordered len mismatch")
        };
        let pb = {
            let ob = match unsafe { &*cell_b.data.get() } {
                RawCollectionData::BTreeMap(o) | RawCollectionData::BTreeSet(o) => o,
                _ => unreachable!(),
            };
            next_ordered_ptr(ob, &mut cb_idx, &mut eb_idx).expect("ordered len mismatch")
        };
        if !unsafe { item.eq_vm(vm, pa, pb, span) }? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Ensures `cell`'s `RawHashTable` has built its open-addressed index (used after `clone()` / bridge import).
/// Caller must already hold an `IterBorrowGuard` on `cell` (or guarantee no structural mutation).
fn ensure_hash_table_indexed(
    cell: &Rc<RawCollectionCell>,
    key_offset: usize,
    key_hash: &HashDispatch,
    vm: &mut VirtualMachine<'_>,
    span: Span,
) -> Result<(), BytecodeError> {
    let (indexed, len) = match unsafe { &*cell.data.get() } {
        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => (t.indexed, t.len()),
        _ => unreachable!("expected HashMap/HashSet backing"),
    };
    if indexed {
        return Ok(());
    }
    let mut hashes = Vec::with_capacity(len);
    for slot in 0..len {
        let key_ptr = {
            let table = match unsafe { &*cell.data.get() } {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            unsafe { table.entries.elem_ptr(slot).add(key_offset) }
        };
        let hash = if key_hash.is_builtin() {
            unsafe { key_hash.hash_builtin(key_ptr) }
        } else {
            unsafe { key_hash.hash_vm(vm, key_ptr, span) }?
        };
        hashes.push(hash);
    }
    let table = match unsafe { &mut *cell.data.get() } {
        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
        _ => unreachable!(),
    };
    if !table.indexed {
        table.publish_hashes(hashes);
    }
    Ok(())
}

/// Order-independent zero-`Value` equality for `HashMap<K, V>` and `HashSet<T>`.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn eq_hash_vm(
    is_map: bool,
    key_offset: u32,
    val_offset: u32,
    key_hash: &HashDispatch,
    key_eq: &EqDispatch,
    val_eq: Option<&EqDispatch>,
    vm: &mut VirtualMachine<'_>,
    a: *const u8,
    b: *const u8,
    span: Span,
) -> Result<bool, BytecodeError> {
    let cell_a = Rc::clone(unsafe { &*a.cast::<VmCollection>() }.cell());
    let cell_b = Rc::clone(unsafe { &*b.cast::<VmCollection>() }.cell());
    let len_a = unsafe { &*cell_a.data.get() }.len();
    let len_b = unsafe { &*cell_b.data.get() }.len();
    if len_a != len_b {
        return Ok(false);
    }
    if len_a == 0 {
        return Ok(true);
    }
    let _ga = IterBorrowGuard::acquire(&cell_a, span)?;
    let _gb = IterBorrowGuard::acquire(&cell_b, span)?;
    let k_off = key_offset as usize;
    let v_off = val_offset as usize;
    ensure_hash_table_indexed(&cell_b, k_off, key_hash, vm, span)?;
    let fast_lookup = key_hash.is_builtin() && key_eq.is_builtin();
    for i in 0..len_a {
        let (entry_a, cached_hash) = {
            let table_a = match unsafe { &*cell_a.data.get() } {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            let ptr = unsafe { table_a.entries.elem_ptr(i) };
            let h = table_a.indexed.then(|| table_a.hashes[i]);
            (ptr, h)
        };
        let key_a = unsafe { entry_a.add(k_off) };
        let hash = match cached_hash {
            Some(h) => h,
            None if key_hash.is_builtin() => unsafe { key_hash.hash_builtin(key_a) },
            None => unsafe { key_hash.hash_vm(vm, key_a, span) }?,
        };
        let found_slot = if fast_lookup {
            let table_b = match unsafe { &*cell_b.data.get() } {
                RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                _ => unreachable!(),
            };
            table_b
                .find_slot::<std::convert::Infallible>(hash, |slot_b| {
                    let key_b = unsafe { table_b.entries.elem_ptr(slot_b).add(k_off) };
                    Ok(unsafe { key_eq.eq_builtin(key_b, key_a) })
                })
                .unwrap()
        } else {
            // Collect candidate slots with matching hash before invoking reentrant key_eq.
            let candidates: Vec<usize> = {
                let table_b = match unsafe { &*cell_b.data.get() } {
                    RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                    _ => unreachable!(),
                };
                let mut out = Vec::new();
                let _ = table_b.find_slot::<std::convert::Infallible>(hash, |slot_b| {
                    out.push(slot_b);
                    Ok(false)
                });
                out
            };
            let mut matched = None;
            for slot_b in candidates {
                let key_b = {
                    let table_b = match unsafe { &*cell_b.data.get() } {
                        RawCollectionData::HashMap(t) | RawCollectionData::HashSet(t) => t,
                        _ => unreachable!(),
                    };
                    unsafe { table_b.entries.elem_ptr(slot_b).add(k_off) }
                };
                if unsafe { key_eq.eq_vm(vm, key_b, key_a, span) }? {
                    matched = Some(slot_b);
                    break;
                }
            }
            matched
        };
        let Some(slot_b) = found_slot else {
            return Ok(false);
        };
        if is_map {
            let val_eq = val_eq.expect("HashMap EqDispatch requires val_eq");
            let val_a = unsafe { entry_a.add(v_off) };
            let val_b = {
                let table_b = match unsafe { &*cell_b.data.get() } {
                    RawCollectionData::HashMap(t) => t,
                    _ => unreachable!(),
                };
                unsafe { table_b.entries.elem_ptr(slot_b).add(v_off) }
            };
            let same_val = if val_eq.is_builtin() {
                unsafe { val_eq.eq_builtin(val_a, val_b) }
            } else {
                unsafe { val_eq.eq_vm(vm, val_a, val_b, span) }?
            };
            if !same_val {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
