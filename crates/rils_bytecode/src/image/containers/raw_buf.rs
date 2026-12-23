//! Untyped target-aligned raw byte buffers (`RawBuf` and `RawDequeBuf`) for VM collections.

use std::{
    alloc::{Layout, alloc, dealloc, realloc},
    ptr::{self, NonNull},
};

use rils_native::LayoutId;

use crate::image::{LayoutTable, raw_ops};

/// Growable contiguous raw byte buffer holding `len` initialized values of `elem_layout`.
pub(in crate::image) struct RawBuf {
    ptr: NonNull<u8>,
    len: usize,
    cap: usize,
    pub(in crate::image) elem_size: usize,
    pub(in crate::image) elem_align: usize,
    pub(in crate::image) stride: usize,
    pub(in crate::image) elem_layout: LayoutId,
    pub(in crate::image) needs_drop: bool,
}

#[inline]
fn round_up(size: usize, align: usize) -> usize {
    let mask = align.saturating_sub(1);
    (size + mask) & !mask
}

impl RawBuf {
    pub(in crate::image) fn new(elem_layout: LayoutId, layouts: &LayoutTable) -> Self {
        let layout = layouts.get(elem_layout);
        let elem_size = layout.size as usize;
        let elem_align = usize::from(layout.align).max(1);
        let stride = round_up(elem_size, elem_align);
        Self {
            ptr: NonNull::dangling(),
            len: 0,
            cap: if stride == 0 { usize::MAX } else { 0 },
            elem_size,
            elem_align,
            stride,
            elem_layout,
            needs_drop: layout.needs_drop(),
        }
    }

    pub(in crate::image) fn with_capacity(
        elem_layout: LayoutId,
        layouts: &LayoutTable,
        capacity: usize,
    ) -> Self {
        Self::try_with_capacity(elem_layout, layouts, capacity)
            .expect("RawBuf::with_capacity allocation failed")
    }

    pub(in crate::image) fn try_with_capacity(
        elem_layout: LayoutId,
        layouts: &LayoutTable,
        capacity: usize,
    ) -> Result<Self, String> {
        let mut buf = Self::new(elem_layout, layouts);
        if capacity > 0 && buf.stride > 0 {
            let bytes = capacity
                .checked_mul(buf.stride)
                .ok_or_else(|| "capacity overflow".to_owned())?;
            let layout = Layout::from_size_align(bytes, buf.elem_align)
                .map_err(|_| "capacity overflow".to_owned())?;
            let raw = unsafe { alloc(layout) };
            buf.ptr = NonNull::new(raw).ok_or_else(|| "out of memory".to_owned())?;
            buf.cap = capacity;
        }
        Ok(buf)
    }

    #[inline]
    pub(in crate::image) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(in crate::image) fn capacity(&self) -> usize {
        self.cap
    }

    #[inline]
    pub(in crate::image) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns a pointer to element `index`.
    ///
    /// # Safety
    /// `index` must be `< self.len` (or `<= self.cap` when writing into newly reserved space).
    #[inline]
    pub(in crate::image) unsafe fn elem_ptr(&self, index: usize) -> *mut u8 {
        if self.stride == 0 {
            self.ptr.as_ptr()
        } else {
            unsafe { self.ptr.as_ptr().add(index * self.stride) }
        }
    }

    pub(in crate::image) fn try_reserve(&mut self, additional: usize) -> Result<(), String> {
        if self.stride == 0 {
            return Ok(());
        }
        let needed = self
            .len
            .checked_add(additional)
            .ok_or_else(|| "capacity overflow".to_owned())?;
        if needed <= self.cap {
            return Ok(());
        }
        let new_cap = needed.max(self.cap.saturating_mul(2)).max(4);
        let new_bytes = new_cap
            .checked_mul(self.stride)
            .ok_or_else(|| "capacity overflow".to_owned())?;
        let new_layout = Layout::from_size_align(new_bytes, self.elem_align)
            .map_err(|_| "capacity overflow".to_owned())?;
        let raw = if self.cap == 0 {
            unsafe { alloc(new_layout) }
        } else {
            let old_layout = Layout::from_size_align(self.cap * self.stride, self.elem_align)
                .map_err(|_| "capacity overflow".to_owned())?;
            unsafe { realloc(self.ptr.as_ptr(), old_layout, new_bytes) }
        };
        self.ptr = NonNull::new(raw).ok_or_else(|| "out of memory".to_owned())?;
        self.cap = new_cap;
        Ok(())
    }

    pub(in crate::image) fn reserve(&mut self, additional: usize) {
        self.try_reserve(additional)
            .expect("RawBuf capacity overflow");
    }

    /// Appends one initialized element copied from `src` (moving ownership into this buffer).
    ///
    /// # Safety
    /// `src` must point to an initialized value of `self.elem_layout` whose ownership is moved.
    #[inline]
    pub(in crate::image) unsafe fn push_raw(&mut self, src: *const u8) {
        if self.len == self.cap {
            self.reserve(1);
        }
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(src, self.elem_ptr(self.len), self.elem_size);
            }
        }
        self.len += 1;
    }

    /// Allocates space for one uninitialized element at the back and returns a writable pointer.
    /// Caller MUST initialize the returned slot before dropping or reading the buffer.
    #[inline]
    pub(in crate::image) unsafe fn push_uninit(&mut self) -> *mut u8 {
        if self.len == self.cap {
            self.reserve(1);
        }
        let slot = unsafe { self.elem_ptr(self.len) };
        self.len += 1;
        slot
    }

    /// Pops the last element into uninitialized `dst`, returning `false` when empty.
    ///
    /// # Safety
    /// `dst` must point to aligned uninitialized storage sized for `self.elem_layout`.
    #[inline]
    pub(in crate::image) unsafe fn pop_raw(&mut self, dst: *mut u8) -> bool {
        if self.len == 0 {
            return false;
        }
        self.len -= 1;
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(self.elem_ptr(self.len), dst, self.elem_size);
            }
        }
        true
    }

    /// Inserts one initialized element at `index`, shifting `[index..len)` right by 1.
    ///
    /// # Safety
    /// `index <= self.len` and `src` holds an initialized value whose ownership is moved.
    pub(in crate::image) unsafe fn insert_raw(&mut self, index: usize, src: *const u8) {
        debug_assert!(index <= self.len);
        if self.len == self.cap {
            self.reserve(1);
        }
        let tail = self.len - index;
        if self.stride > 0 && tail > 0 {
            unsafe {
                ptr::copy(
                    self.elem_ptr(index),
                    self.elem_ptr(index + 1),
                    tail * self.stride,
                );
            }
        }
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(src, self.elem_ptr(index), self.elem_size);
            }
        }
        self.len += 1;
    }

    /// Removes the element at `index` into `dst`, shifting `[index+1..len)` left by 1.
    ///
    /// # Safety
    /// `index < self.len` and `dst` is aligned uninitialized storage for `self.elem_layout`.
    pub(in crate::image) unsafe fn remove_raw(&mut self, index: usize, dst: *mut u8) {
        debug_assert!(index < self.len);
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(self.elem_ptr(index), dst, self.elem_size);
            }
        }
        let tail = self.len - index - 1;
        if self.stride > 0 && tail > 0 {
            unsafe {
                ptr::copy(
                    self.elem_ptr(index + 1),
                    self.elem_ptr(index),
                    tail * self.stride,
                );
            }
        }
        self.len -= 1;
    }

    /// Removes the element at `index` into `dst`, moving the final element into `index`.
    ///
    /// # Safety
    /// `index < self.len` and `dst` is aligned uninitialized storage for `self.elem_layout`.
    pub(in crate::image) unsafe fn swap_remove_raw(&mut self, index: usize, dst: *mut u8) {
        debug_assert!(index < self.len);
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(self.elem_ptr(index), dst, self.elem_size);
            }
        }
        self.len -= 1;
        if index != self.len && self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(
                    self.elem_ptr(self.len),
                    self.elem_ptr(index),
                    self.elem_size,
                );
            }
        }
    }

    /// Swaps elements at `a` and `b` in place.
    ///
    /// # Safety
    /// `a < self.len` and `b < self.len`.
    #[inline]
    pub(in crate::image) unsafe fn swap(&mut self, a: usize, b: usize) {
        if a == b || self.elem_size == 0 {
            return;
        }
        unsafe {
            ptr::swap_nonoverlapping(self.elem_ptr(a), self.elem_ptr(b), self.elem_size);
        }
    }

    /// Moves all elements from `other` onto the back of `self`, leaving `other` empty.
    pub(in crate::image) unsafe fn append_from(&mut self, other: &mut Self) {
        if other.len == 0 {
            return;
        }
        debug_assert_eq!(self.stride, other.stride);
        self.reserve(other.len);
        if self.stride > 0 {
            unsafe {
                ptr::copy_nonoverlapping(
                    other.ptr.as_ptr(),
                    self.elem_ptr(self.len),
                    other.len * self.stride,
                );
            }
        }
        self.len += other.len;
        other.len = 0;
    }

    /// Splits off `[at..len)` into a new `RawBuf`, keeping `[0..at)` in `self`.
    pub(in crate::image) unsafe fn split_off(&mut self, at: usize, layouts: &LayoutTable) -> Self {
        debug_assert!(at <= self.len);
        let right_len = self.len - at;
        let mut right = Self::with_capacity(self.elem_layout, layouts, right_len);
        if right_len > 0 && self.stride > 0 {
            unsafe {
                ptr::copy_nonoverlapping(
                    self.elem_ptr(at),
                    right.ptr.as_ptr(),
                    right_len * self.stride,
                );
            }
        }
        right.len = right_len;
        self.len = at;
        right
    }

    /// Drops elements in `[new_len..len)` in reverse order and sets `len = new_len`.
    pub(in crate::image) unsafe fn truncate(&mut self, new_len: usize, layouts: &LayoutTable) {
        if new_len >= self.len {
            return;
        }
        let old_len = self.len;
        self.len = new_len;
        if self.needs_drop {
            for index in (new_len..old_len).rev() {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        self.elem_ptr(index),
                        self.elem_layout,
                        layouts,
                    );
                }
            }
        }
    }

    /// Drops elements in `[start..end)` (used by owned iterators dropping remaining elements).
    pub(in crate::image) unsafe fn drop_range(
        &mut self,
        start: usize,
        end: usize,
        layouts: &LayoutTable,
    ) {
        if self.needs_drop {
            for index in (start..end).rev() {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        self.elem_ptr(index),
                        self.elem_layout,
                        layouts,
                    );
                }
            }
        }
    }

    /// Sets `len` directly after externally initializing `0..len` slots.
    #[inline]
    pub(in crate::image) unsafe fn set_len(&mut self, len: usize) {
        self.len = len;
    }

    /// Sets `len = 0` without running element destructors (after moving elements out).
    #[inline]
    pub(in crate::image) fn set_len_zero(&mut self) {
        self.len = 0;
    }

    /// Drops all remaining initialized elements and frees the backing allocation.
    pub(in crate::image) unsafe fn drop_all(&mut self, layouts: &LayoutTable) {
        unsafe { self.truncate(0, layouts) };
        if self.stride > 0 && self.cap > 0 {
            let layout = Layout::from_size_align(self.cap * self.stride, self.elem_align)
                .expect("valid RawBuf layout");
            unsafe { dealloc(self.ptr.as_ptr(), layout) };
            self.ptr = NonNull::dangling();
            self.cap = 0;
        }
    }
}

/// Power-of-two ring buffer providing O(1) `push_front`, `push_back`, `pop_front`, `pop_back`.
pub(in crate::image) struct RawDequeBuf {
    ptr: NonNull<u8>,
    head: usize,
    len: usize,
    cap: usize, // Always 0 or a power of two (unless stride == 0, where cap == usize::MAX).
    pub(in crate::image) elem_size: usize,
    pub(in crate::image) elem_align: usize,
    pub(in crate::image) stride: usize,
    pub(in crate::image) elem_layout: LayoutId,
    pub(in crate::image) needs_drop: bool,
}

impl RawDequeBuf {
    pub(in crate::image) fn new(elem_layout: LayoutId, layouts: &LayoutTable) -> Self {
        let layout = layouts.get(elem_layout);
        let elem_size = layout.size as usize;
        let elem_align = usize::from(layout.align).max(1);
        let stride = round_up(elem_size, elem_align);
        Self {
            ptr: NonNull::dangling(),
            head: 0,
            len: 0,
            cap: if stride == 0 { usize::MAX } else { 0 },
            elem_size,
            elem_align,
            stride,
            elem_layout,
            needs_drop: layout.needs_drop(),
        }
    }

    #[inline]
    pub(in crate::image) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(in crate::image) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    unsafe fn phys_ptr(&self, phys: usize) -> *mut u8 {
        if self.stride == 0 {
            self.ptr.as_ptr()
        } else {
            unsafe { self.ptr.as_ptr().add(phys * self.stride) }
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn elem_ptr(&self, logical: usize) -> *mut u8 {
        if self.stride == 0 {
            self.ptr.as_ptr()
        } else {
            let phys = (self.head + logical) & (self.cap - 1);
            unsafe { self.phys_ptr(phys) }
        }
    }

    fn grow(&mut self) {
        if self.stride == 0 {
            return;
        }
        let new_cap = if self.cap == 0 { 8 } else { self.cap * 2 };
        let new_bytes = new_cap
            .checked_mul(self.stride)
            .expect("RawDequeBuf capacity overflow");
        let new_layout =
            Layout::from_size_align(new_bytes, self.elem_align).expect("valid deque layout");
        let raw = unsafe { alloc(new_layout) };
        let new_ptr = NonNull::new(raw).expect("RawDequeBuf allocation failed");

        if self.len > 0 {
            let first_len = (self.cap - self.head).min(self.len);
            let second_len = self.len - first_len;
            unsafe {
                ptr::copy_nonoverlapping(
                    self.phys_ptr(self.head),
                    new_ptr.as_ptr(),
                    first_len * self.stride,
                );
                if second_len > 0 {
                    ptr::copy_nonoverlapping(
                        self.ptr.as_ptr(),
                        new_ptr.as_ptr().add(first_len * self.stride),
                        second_len * self.stride,
                    );
                }
            }
        }
        if self.cap > 0 {
            let old_layout = Layout::from_size_align(self.cap * self.stride, self.elem_align)
                .expect("valid old deque layout");
            unsafe { dealloc(self.ptr.as_ptr(), old_layout) };
        }
        self.ptr = new_ptr;
        self.head = 0;
        self.cap = new_cap;
    }

    #[inline]
    pub(in crate::image) unsafe fn push_back_raw(&mut self, src: *const u8) {
        if self.len == self.cap {
            self.grow();
        }
        if self.elem_size > 0 {
            let phys = (self.head + self.len) & (self.cap - 1);
            unsafe {
                ptr::copy_nonoverlapping(src, self.phys_ptr(phys), self.elem_size);
            }
        }
        self.len += 1;
    }

    #[inline]
    pub(in crate::image) unsafe fn push_front_raw(&mut self, src: *const u8) {
        if self.len == self.cap {
            self.grow();
        }
        if self.stride > 0 {
            self.head = self.head.wrapping_sub(1) & (self.cap - 1);
            if self.elem_size > 0 {
                unsafe {
                    ptr::copy_nonoverlapping(src, self.phys_ptr(self.head), self.elem_size);
                }
            }
        }
        self.len += 1;
    }

    #[inline]
    pub(in crate::image) unsafe fn pop_front_raw(&mut self, dst: *mut u8) -> bool {
        if self.len == 0 {
            return false;
        }
        if self.elem_size > 0 {
            unsafe {
                ptr::copy_nonoverlapping(self.phys_ptr(self.head), dst, self.elem_size);
            }
        }
        if self.stride > 0 {
            self.head = (self.head + 1) & (self.cap - 1);
        }
        self.len -= 1;
        true
    }

    #[inline]
    pub(in crate::image) unsafe fn pop_back_raw(&mut self, dst: *mut u8) -> bool {
        if self.len == 0 {
            return false;
        }
        self.len -= 1;
        if self.elem_size > 0 {
            let phys = (self.head + self.len) & (self.cap - 1);
            unsafe {
                ptr::copy_nonoverlapping(self.phys_ptr(phys), dst, self.elem_size);
            }
        }
        true
    }

    #[inline]
    pub(in crate::image) fn set_len_zero(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub(in crate::image) unsafe fn clear(&mut self, layouts: &LayoutTable) {
        if self.needs_drop {
            for index in (0..self.len).rev() {
                unsafe {
                    raw_ops::drop_fully_initialized(
                        self.elem_ptr(index),
                        self.elem_layout,
                        layouts,
                    );
                }
            }
        }
        self.head = 0;
        self.len = 0;
    }

    pub(in crate::image) unsafe fn drop_all(&mut self, layouts: &LayoutTable) {
        unsafe { self.clear(layouts) };
        if self.stride > 0 && self.cap > 0 {
            let layout = Layout::from_size_align(self.cap * self.stride, self.elem_align)
                .expect("valid deque layout");
            unsafe { dealloc(self.ptr.as_ptr(), layout) };
            self.ptr = NonNull::dangling();
            self.cap = 0;
        }
    }
}
