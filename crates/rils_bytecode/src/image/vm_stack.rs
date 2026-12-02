//! Stable-address slab linear stack (`VmStack`) for linear VM call frames.
//!
//! Slabs are never reallocated once created, guaranteeing that stack pointers
//! (`VmRef`) into active caller frames remain valid across deep recursion.

use std::{
    alloc::{Layout, alloc, dealloc},
    ptr::NonNull,
};

use super::{BytecodeError, Span};

const STACK_SLAB_BYTES: usize = 64 * 1024;
const STACK_SLAB_ALIGN: usize = 16;

struct AlignedSlab {
    base: NonNull<u8>,
    capacity: usize,
    used: usize,
}

impl AlignedSlab {
    fn new(min_bytes: usize, span: Span) -> Result<Self, BytecodeError> {
        let capacity = min_bytes.max(STACK_SLAB_BYTES);
        let capacity = (capacity + STACK_SLAB_ALIGN - 1) & !(STACK_SLAB_ALIGN - 1);
        let layout = Layout::from_size_align(capacity, STACK_SLAB_ALIGN)
            .map_err(|_| BytecodeError::new("VM stack slab layout overflow", span))?;
        // SAFETY: `capacity >= STACK_SLAB_BYTES > 0` and alignment is 16.
        let raw = unsafe { alloc(layout) };
        let base = NonNull::new(raw)
            .ok_or_else(|| BytecodeError::new("failed to allocate VM stack slab", span))?;
        Ok(Self {
            base,
            capacity,
            used: 0,
        })
    }
}

impl Drop for AlignedSlab {
    fn drop(&mut self) {
        let layout =
            Layout::from_size_align(self.capacity, STACK_SLAB_ALIGN).expect("valid slab layout");
        // SAFETY: `self.base` was allocated with `layout` in `AlignedSlab::new`.
        unsafe { dealloc(self.base.as_ptr(), layout) };
    }
}

/// Checkpoint recorded before pushing a frame, enabling O(1) frame release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::image) struct StackMark {
    slab_index: u32,
    used: u32,
}

/// Reusable slab-backed linear stack owned by a `VmInstance`.
pub(in crate::image) struct VmStack {
    slabs: Vec<AlignedSlab>,
    active_slab: usize,
}

impl Default for VmStack {
    fn default() -> Self {
        Self::new()
    }
}

impl VmStack {
    pub(in crate::image) fn new() -> Self {
        Self {
            slabs: Vec::new(),
            active_slab: 0,
        }
    }

    /// Allocates a 16-byte-aligned frame region in O(1) without moving existing slabs.
    #[inline]
    pub(in crate::image) fn alloc_frame(
        &mut self,
        bytes: u32,
        span: Span,
    ) -> Result<(NonNull<u8>, StackMark), BytecodeError> {
        debug_assert_eq!(bytes % STACK_SLAB_ALIGN as u32, 0);
        let bytes_usize = bytes as usize;
        if let Some(slab) = self.slabs.get_mut(self.active_slab)
            && slab.used.saturating_add(bytes_usize) <= slab.capacity
        {
            let mark = StackMark {
                slab_index: self.active_slab as u32,
                used: slab.used as u32,
            };
            let ptr = unsafe { NonNull::new_unchecked(slab.base.as_ptr().add(slab.used)) };
            slab.used += bytes_usize;
            return Ok((ptr, mark));
        }
        self.alloc_frame_slow(bytes_usize, span)
    }

    #[cold]
    fn alloc_frame_slow(
        &mut self,
        bytes: usize,
        span: Span,
    ) -> Result<(NonNull<u8>, StackMark), BytecodeError> {
        let mark = if let Some(slab) = self.slabs.get(self.active_slab) {
            StackMark {
                slab_index: self.active_slab as u32,
                used: slab.used as u32,
            }
        } else {
            StackMark {
                slab_index: 0,
                used: 0,
            }
        };

        // Reuse an already-allocated subsequent slab if one fits.
        let search_start = if self.slabs.is_empty() {
            0
        } else {
            self.active_slab + 1
        };
        for index in search_start..self.slabs.len() {
            if self.slabs[index].capacity >= bytes {
                self.active_slab = index;
                let slab = &mut self.slabs[index];
                slab.used = bytes;
                return Ok((slab.base, mark));
            }
        }

        let mut slab = AlignedSlab::new(bytes, span)?;
        slab.used = bytes;
        let ptr = slab.base;
        self.slabs.push(slab);
        self.active_slab = self.slabs.len() - 1;
        Ok((ptr, mark))
    }

    /// Rolls the stack back to `mark` in O(1), keeping slabs warm for future calls.
    #[inline]
    pub(in crate::image) fn restore(&mut self, mark: StackMark) {
        let target = mark.slab_index as usize;
        if self.active_slab > target {
            for slab in &mut self.slabs[target + 1..=self.active_slab] {
                slab.used = 0;
            }
            self.active_slab = target;
        }
        if let Some(slab) = self.slabs.get_mut(target) {
            slab.used = mark.used as usize;
        }
    }

    #[allow(dead_code)]
    pub(in crate::image) fn reset(&mut self) {
        for slab in &mut self.slabs {
            slab.used = 0;
        }
        self.active_slab = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slab_alloc_preserves_alignment_and_pointer_stability_across_growth() {
        let mut stack = VmStack::new();
        let (first, mark1) = stack.alloc_frame(64, Span::default()).unwrap();
        assert_eq!(first.as_ptr() as usize % 16, 0);
        unsafe { first.as_ptr().cast::<u64>().write(0xDEAD_BEEF_CAFE_BABEu64) };

        // Force allocation of a second slab.
        let (big, mark2) = stack.alloc_frame(128 * 1024, Span::default()).unwrap();
        assert_eq!(big.as_ptr() as usize % 16, 0);
        assert_ne!(first, big);
        // First slab pointer must remain untouched and readable.
        assert_eq!(
            unsafe { first.as_ptr().cast::<u64>().read() },
            0xDEAD_BEEF_CAFE_BABEu64
        );

        stack.restore(mark2);
        assert_eq!(
            unsafe { first.as_ptr().cast::<u64>().read() },
            0xDEAD_BEEF_CAFE_BABEu64
        );

        // Re-allocating reuses the warm second slab without growing `slabs`.
        let slabs_before = stack.slabs.len();
        let (reused, mark3) = stack.alloc_frame(128 * 1024, Span::default()).unwrap();
        assert_eq!(reused, big);
        assert_eq!(stack.slabs.len(), slabs_before);

        stack.restore(mark3);
        stack.restore(mark1);
        assert_eq!(stack.slabs[0].used, 0);
    }
}
