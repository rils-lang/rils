//! Two-level sorted chunk table for `BTreeMap<K, V>` / `BTreeSet<T>` and binary max-heap helpers.

use std::{cmp::Ordering, ptr};

use rils_native::LayoutId;

use crate::image::{LayoutTable, VmString};

use super::raw_buf::RawBuf;

/// Maximum entries per sorted chunk before splitting into two half-full chunks.
const CHUNK_MAX: usize = 128;

/// Cache-friendly 2-level sorted chunk table providing O(log N) lookup, L1-local insert/remove,
/// O(1) `len` / `first` / `last`, and linear sorted iteration.
pub(in crate::image) struct RawOrderedTable {
    pub(in crate::image) chunks: Vec<RawBuf>,
    pub(in crate::image) total_len: usize,
    pub(in crate::image) entry_layout: LayoutId,
}

impl RawOrderedTable {
    pub(in crate::image) fn new(entry_layout: LayoutId) -> Self {
        Self {
            chunks: Vec::new(),
            total_len: 0,
            entry_layout,
        }
    }

    #[inline]
    pub(in crate::image) fn len(&self) -> usize {
        self.total_len
    }

    #[inline]
    pub(in crate::image) unsafe fn first_ptr(&self) -> Option<*mut u8> {
        let chunk = self.chunks.first()?;
        debug_assert!(!chunk.is_empty());
        Some(unsafe { chunk.elem_ptr(0) })
    }

    #[inline]
    pub(in crate::image) unsafe fn last_ptr(&self) -> Option<*mut u8> {
        let chunk = self.chunks.last()?;
        debug_assert!(!chunk.is_empty());
        Some(unsafe { chunk.elem_ptr(chunk.len() - 1) })
    }

    /// Locates the `(chunk_idx, elem_idx, found)` position for a key using binary search.
    ///
    /// `cmp_entry(entry_ptr)` must return `entry_key.cmp(search_key)`.
    #[inline]
    pub(in crate::image) fn binary_search<E>(
        &self,
        mut cmp_entry: impl FnMut(*const u8) -> Result<Ordering, E>,
    ) -> Result<(usize, usize, bool), E> {
        let num_chunks = self.chunks.len();
        if num_chunks == 0 {
            return Ok((0, 0, false));
        }
        // Fast path: single-chunk table skips outer chunk binary search completely.
        let lo = if num_chunks == 1 {
            0
        } else {
            let mut lo = 0usize;
            let mut hi = num_chunks;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let chunk = unsafe { self.chunks.get_unchecked(mid) };
                let last_ptr = unsafe { chunk.elem_ptr(chunk.len() - 1) };
                match cmp_entry(last_ptr)? {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Equal => return Ok((mid, chunk.len() - 1, true)),
                    Ordering::Greater => hi = mid,
                }
            }
            if lo == num_chunks {
                let last_chunk = num_chunks - 1;
                return Ok((last_chunk, self.chunks[last_chunk].len(), false));
            }
            lo
        };
        // Binary search inside `self.chunks[lo]`.
        let chunk = unsafe { self.chunks.get_unchecked(lo) };
        let mut c_lo = 0usize;
        let mut c_hi = chunk.len();
        while c_lo < c_hi {
            let mid = c_lo + (c_hi - c_lo) / 2;
            let ptr = unsafe { chunk.elem_ptr(mid) };
            match cmp_entry(ptr)? {
                Ordering::Less => c_lo = mid + 1,
                Ordering::Equal => return Ok((lo, mid, true)),
                Ordering::Greater => c_hi = mid,
            }
        }
        Ok((lo, c_lo, false))
    }

    /// Monomorphized binary search for `i32` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn binary_search_i32(
        &self,
        key: i32,
        key_offset: usize,
    ) -> (usize, usize, bool) {
        self.binary_search::<std::convert::Infallible>(|entry_ptr| {
            let k = unsafe { ptr::read(entry_ptr.add(key_offset).cast::<i32>()) };
            Ok(k.cmp(&key))
        })
        .unwrap()
    }

    /// Monomorphized binary search for `i64` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn binary_search_i64(
        &self,
        key: i64,
        key_offset: usize,
    ) -> (usize, usize, bool) {
        self.binary_search::<std::convert::Infallible>(|entry_ptr| {
            let k = unsafe { ptr::read(entry_ptr.add(key_offset).cast::<i64>()) };
            Ok(k.cmp(&key))
        })
        .unwrap()
    }

    /// Monomorphized binary search for `usize` keys at `key_offset`.
    #[inline]
    pub(in crate::image) unsafe fn binary_search_usize(
        &self,
        key: usize,
        key_offset: usize,
    ) -> (usize, usize, bool) {
        self.binary_search::<std::convert::Infallible>(|entry_ptr| {
            let k = unsafe { ptr::read(entry_ptr.add(key_offset).cast::<usize>()) };
            Ok(k.cmp(&key))
        })
        .unwrap()
    }

    /// Monomorphized binary search for `VmString` keys at `key_offset` compared against `&str`.
    #[inline]
    pub(in crate::image) unsafe fn binary_search_str(
        &self,
        query: &str,
        key_offset: usize,
    ) -> (usize, usize, bool) {
        self.binary_search::<std::convert::Infallible>(|entry_ptr| {
            let s = unsafe { (*entry_ptr.add(key_offset).cast::<VmString>()).as_str() };
            Ok(s.cmp(query))
        })
        .unwrap()
    }

    /// Inserts an initialized entry at `(chunk_idx, elem_idx)`, splitting full chunks in half.
    ///
    /// # Safety
    /// `src` must hold an initialized value of `self.entry_layout` whose ownership is moved.
    pub(in crate::image) unsafe fn insert_at(
        &mut self,
        chunk_idx: usize,
        elem_idx: usize,
        src: *const u8,
        layouts: &LayoutTable,
    ) {
        if self.chunks.is_empty() {
            let mut chunk = RawBuf::with_capacity(self.entry_layout, layouts, 8);
            unsafe { chunk.push_raw(src) };
            self.chunks.push(chunk);
            self.total_len = 1;
            return;
        }
        let chunk = &mut self.chunks[chunk_idx];
        unsafe { chunk.insert_raw(elem_idx, src) };
        self.total_len += 1;
        if chunk.len() > CHUNK_MAX {
            let mid = chunk.len() / 2;
            let right = unsafe { chunk.split_off(mid, layouts) };
            self.chunks.insert(chunk_idx + 1, right);
        }
    }

    /// Appends an already-sorted entry to the back (used when importing sorted sequences).
    ///
    /// # Safety
    /// `src` must hold an initialized value of `self.entry_layout` whose ownership is moved.
    pub(in crate::image) unsafe fn push_sorted_back(
        &mut self,
        src: *const u8,
        layouts: &LayoutTable,
    ) {
        if self
            .chunks
            .last()
            .is_none_or(|chunk| chunk.len() >= CHUNK_MAX)
        {
            let mut chunk = RawBuf::with_capacity(self.entry_layout, layouts, 16);
            unsafe { chunk.push_raw(src) };
            self.chunks.push(chunk);
        } else if let Some(chunk) = self.chunks.last_mut() {
            unsafe { chunk.push_raw(src) };
        }
        self.total_len += 1;
    }

    /// Removes the entry at `(chunk_idx, elem_idx)` into `dst`, dropping the chunk if empty.
    ///
    /// # Safety
    /// `chunk_idx < self.chunks.len()`, `elem_idx < self.chunks[chunk_idx].len()`, and `dst` is
    /// aligned uninitialized storage sized for `self.entry_layout`.
    pub(in crate::image) unsafe fn remove_at(
        &mut self,
        chunk_idx: usize,
        elem_idx: usize,
        dst: *mut u8,
        layouts: &LayoutTable,
    ) {
        let chunk = &mut self.chunks[chunk_idx];
        unsafe { chunk.remove_raw(elem_idx, dst) };
        self.total_len -= 1;
        if chunk.is_empty() {
            let mut empty = self.chunks.remove(chunk_idx);
            unsafe { empty.drop_all(layouts) };
        }
    }

    pub(in crate::image) fn clear(&mut self, layouts: &LayoutTable) {
        for mut chunk in self.chunks.drain(..) {
            unsafe { chunk.drop_all(layouts) };
        }
        self.total_len = 0;
    }

    pub(in crate::image) fn drop_all(&mut self, layouts: &LayoutTable) {
        self.clear(layouts);
    }
}

/// Sifts the newly appended last element of `buf` up to restore max-heap order.
///
/// `cmp_ptrs(a, b)` returns `a.cmp(b)`. Only for non-reentrant built-in comparators.
#[inline]
pub(in crate::image) unsafe fn heap_sift_up_in_place(
    buf: &mut RawBuf,
    mut cmp_ptrs: impl FnMut(*const u8, *const u8) -> Ordering,
) {
    let mut child = buf.len().saturating_sub(1);
    while child > 0 {
        let parent = (child - 1) / 2;
        let child_ptr = unsafe { buf.elem_ptr(child) };
        let parent_ptr = unsafe { buf.elem_ptr(parent) };
        if cmp_ptrs(child_ptr, parent_ptr) != Ordering::Greater {
            break;
        }
        unsafe { buf.swap(child, parent) };
        child = parent;
    }
}

/// Sifts the root element (`0`) of `buf` down to restore max-heap order.
///
/// Only for non-reentrant built-in comparators.
#[inline]
pub(in crate::image) unsafe fn heap_sift_down_in_place(
    buf: &mut RawBuf,
    cmp_ptrs: impl FnMut(*const u8, *const u8) -> Ordering,
) {
    unsafe { heap_sift_down_from_in_place(buf, 0, cmp_ptrs) };
}

/// Sifts the element at `start` down within `buf` to restore max-heap order.
///
/// Only for non-reentrant built-in comparators.
#[inline]
pub(in crate::image) unsafe fn heap_sift_down_from_in_place(
    buf: &mut RawBuf,
    start: usize,
    mut cmp_ptrs: impl FnMut(*const u8, *const u8) -> Ordering,
) {
    let len = buf.len();
    let mut parent = start;
    loop {
        let left = parent * 2 + 1;
        if left >= len {
            break;
        }
        let right = left + 1;
        let best = if right < len
            && cmp_ptrs(unsafe { buf.elem_ptr(right) }, unsafe {
                buf.elem_ptr(left)
            }) == Ordering::Greater
        {
            right
        } else {
            left
        };
        if cmp_ptrs(unsafe { buf.elem_ptr(best) }, unsafe {
            buf.elem_ptr(parent)
        }) != Ordering::Greater
        {
            break;
        }
        unsafe { buf.swap(parent, best) };
        parent = best;
    }
}
