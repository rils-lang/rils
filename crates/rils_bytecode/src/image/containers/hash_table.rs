//! Dense-entry open-addressed hash table for VM `HashMap<K, V>` and `HashSet<T>`.

use std::ptr;

use rils_native::LayoutId;

use crate::image::{LayoutTable, VmString};

use super::raw_buf::RawBuf;

const EMPTY: u32 = u32::MAX;
const TOMBSTONE: u32 = u32::MAX - 1;

/// Dense `RawBuf` of `(K, V)` (or `T`) entries paired with an open-addressed hash index.
///
/// Preserves exact insertion / swap-remove order in `entries` for parity with `rils_stdlib`.
/// Supports lazy index construction (`indexed == false`) when imported from `Value::Dynamic`.
pub(in crate::image) struct RawHashTable {
    pub(in crate::image) entries: RawBuf,
    pub(in crate::image) hashes: Vec<u64>,
    buckets: Vec<u32>,
    occupied_or_tombstone: usize,
    pub(in crate::image) indexed: bool,
}

impl RawHashTable {
    pub(in crate::image) fn new(entry_layout: LayoutId, layouts: &LayoutTable) -> Self {
        Self {
            entries: RawBuf::new(entry_layout, layouts),
            hashes: Vec::new(),
            buckets: Vec::new(),
            occupied_or_tombstone: 0,
            indexed: true,
        }
    }

    pub(in crate::image) fn from_unindexed_entries(entries: RawBuf) -> Self {
        let indexed = entries.is_empty();
        Self {
            entries,
            hashes: Vec::new(),
            buckets: Vec::new(),
            occupied_or_tombstone: 0,
            indexed,
        }
    }

    #[inline]
    pub(in crate::image) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(in crate::image) fn clear(&mut self, layouts: &LayoutTable) {
        unsafe { self.entries.truncate(0, layouts) };
        self.hashes.clear();
        self.buckets.fill(EMPTY);
        self.occupied_or_tombstone = 0;
        self.indexed = true;
    }

    pub(in crate::image) fn drop_all(&mut self, layouts: &LayoutTable) {
        unsafe { self.entries.drop_all(layouts) };
        self.hashes.clear();
        self.buckets.clear();
        self.occupied_or_tombstone = 0;
    }

    /// Rebuilds the open-addressed bucket table from `self.hashes` at power-of-two size `new_cap`.
    fn rehash(&mut self, new_cap: usize) {
        let cap = new_cap.next_power_of_two().max(8);
        self.buckets.clear();
        self.buckets.resize(cap, EMPTY);
        let mask = cap - 1;
        for (slot, &hash) in self.hashes.iter().enumerate() {
            let mut idx = (hash as usize) & mask;
            while self.buckets[idx] != EMPTY {
                idx = (idx + 1) & mask;
            }
            self.buckets[idx] = slot as u32;
        }
        self.occupied_or_tombstone = self.hashes.len();
    }

    /// Publishes a freshly computed vector of hashes for all current `entries`.
    pub(in crate::image) fn publish_hashes(&mut self, hashes: Vec<u64>) {
        debug_assert_eq!(hashes.len(), self.entries.len());
        self.hashes = hashes;
        let needed = (self.hashes.len() * 10 / 7).saturating_add(4);
        self.rehash(needed);
        self.indexed = true;
    }

    /// Probes buckets matching `hash` and invokes `matches_slot(slot)` on hash matches.
    ///
    /// Returns `Ok(Some(slot))` when found or `Ok(None)` when absent.
    /// Does NOT borrow `self.entries` mutably so callers can safely run re-entrant callbacks.
    #[inline]
    pub(in crate::image) fn find_slot<E>(
        &self,
        hash: u64,
        mut matches_slot: impl FnMut(usize) -> Result<bool, E>,
    ) -> Result<Option<usize>, E> {
        let cap = self.buckets.len();
        if cap == 0 || self.entries.is_empty() {
            return Ok(None);
        }
        let mask = cap - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let bucket = unsafe { *self.buckets.get_unchecked(idx) };
            if bucket == EMPTY {
                return Ok(None);
            }
            if bucket != TOMBSTONE {
                let slot = bucket as usize;
                if unsafe { *self.hashes.get_unchecked(slot) } == hash && matches_slot(slot)? {
                    return Ok(Some(slot));
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    /// Monomorphized probe loop for `i32` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn find_slot_i32(
        &self,
        hash: u64,
        key: i32,
        key_offset: usize,
    ) -> Option<usize> {
        self.find_slot::<std::convert::Infallible>(hash, |slot| {
            let kp = unsafe { self.entries.elem_ptr(slot).add(key_offset) };
            Ok(unsafe { ptr::read(kp.cast::<i32>()) } == key)
        })
        .unwrap()
    }

    /// Monomorphized probe loop for `i64` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn find_slot_i64(
        &self,
        hash: u64,
        key: i64,
        key_offset: usize,
    ) -> Option<usize> {
        self.find_slot::<std::convert::Infallible>(hash, |slot| {
            let kp = unsafe { self.entries.elem_ptr(slot).add(key_offset) };
            Ok(unsafe { ptr::read(kp.cast::<i64>()) } == key)
        })
        .unwrap()
    }

    /// Monomorphized probe loop for `usize` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn find_slot_usize(
        &self,
        hash: u64,
        key: usize,
        key_offset: usize,
    ) -> Option<usize> {
        self.find_slot::<std::convert::Infallible>(hash, |slot| {
            let kp = unsafe { self.entries.elem_ptr(slot).add(key_offset) };
            Ok(unsafe { ptr::read(kp.cast::<usize>()) } == key)
        })
        .unwrap()
    }

    /// Monomorphized probe loop for `VmString` keys at `key_offset` compared against `&str`.
    #[inline]
    pub(in crate::image) unsafe fn find_slot_str(
        &self,
        hash: u64,
        query: &str,
        key_offset: usize,
    ) -> Option<usize> {
        self.find_slot::<std::convert::Infallible>(hash, |slot| {
            let kp = unsafe { self.entries.elem_ptr(slot).add(key_offset) };
            Ok(unsafe { (*kp.cast::<VmString>()).as_str() } == query)
        })
        .unwrap()
    }

    /// Collects candidate entry indices whose stored hash equals `hash` (used before
    /// re-entrant script `PartialEq` callbacks so no borrow of `RawHashTable` is held).
    pub(in crate::image) fn collect_candidates(&self, hash: u64, out: &mut Vec<usize>) {
        out.clear();
        let cap = self.buckets.len();
        if cap == 0 || self.entries.is_empty() {
            return;
        }
        let mask = cap - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let bucket = self.buckets[idx];
            if bucket == EMPTY {
                break;
            }
            if bucket != TOMBSTONE {
                let slot = bucket as usize;
                if self.hashes[slot] == hash {
                    out.push(slot);
                }
            }
            idx = (idx + 1) & mask;
        }
    }

    /// Registers a newly appended entry at `slot = self.entries.len() - 1` with `hash`.
    #[inline]
    pub(in crate::image) fn insert_hash_for_last(&mut self, hash: u64) {
        let slot = self.entries.len() - 1;
        debug_assert_eq!(self.hashes.len(), slot);
        self.hashes.push(hash);
        let len = self.buckets.len();
        if len == 0 || (self.occupied_or_tombstone + 1) * 10 > len * 7 {
            let target = ((self.entries.len() + 1) * 10 / 7).max(8);
            self.rehash(target);
            return;
        }
        let mask = len - 1;
        let mut idx = (hash as usize) & mask;
        let mut first_tombstone = None;
        loop {
            let b = self.buckets[idx];
            if b == EMPTY {
                let target = first_tombstone.unwrap_or(idx);
                if first_tombstone.is_none() {
                    self.occupied_or_tombstone += 1;
                }
                self.buckets[target] = slot as u32;
                return;
            }
            if b == TOMBSTONE && first_tombstone.is_none() {
                first_tombstone = Some(idx);
            }
            idx = (idx + 1) & mask;
        }
    }

    /// Swap-removes entry `slot` into `dst_ptr`, updating both `hashes` and `buckets`.
    ///
    /// # Safety
    /// `slot < self.entries.len()` and `dst_ptr` points to aligned uninitialized storage for
    /// one entry.
    pub(in crate::image) unsafe fn swap_remove_entry(&mut self, slot: usize, dst_ptr: *mut u8) {
        let removed_hash = self.hashes[slot];
        let last_slot = self.entries.len() - 1;
        let last_hash = self.hashes[last_slot];

        // Mark `slot`'s bucket as tombstone.
        if !self.buckets.is_empty() {
            let mask = self.buckets.len() - 1;
            let mut idx = (removed_hash as usize) & mask;
            loop {
                let b = self.buckets[idx];
                if b == slot as u32 {
                    self.buckets[idx] = TOMBSTONE;
                    break;
                }
                debug_assert_ne!(b, EMPTY, "hash bucket missing removed slot");
                idx = (idx + 1) & mask;
            }
            // If another entry moves from `last_slot` into `slot`, update its bucket pointer.
            if last_slot != slot {
                let mut idx = (last_hash as usize) & mask;
                loop {
                    let b = self.buckets[idx];
                    if b == last_slot as u32 {
                        self.buckets[idx] = slot as u32;
                        break;
                    }
                    debug_assert_ne!(b, EMPTY, "hash bucket missing swapped last slot");
                    idx = (idx + 1) & mask;
                }
            }
        }

        self.hashes.swap_remove(slot);
        unsafe { self.entries.swap_remove_raw(slot, dst_ptr) };
    }
}
