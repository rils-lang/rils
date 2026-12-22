//! 24-byte zero-allocation fat lexical references (`VmStrRef` for `&str`, `VmSliceRef` for `&[T]`/`&mut [T]`).
//!
//! Layout (`#[repr(C)]`, 3 machine words = 24 bytes on 64-bit, align 8):
//! - `ptr`: direct pointer to UTF-8 bytes or first slice element (`NonNull::dangling()` when empty).
//! - `len`: byte length (`&str`) or element count (`&[T]`).
//! - `guard_tagged`: exact same lease encoding as `VmRef::guard_tagged`, with `0` denoting a
//!   static/program-lifetime borrow (`STATIC_DEPTH`, zero-cost copy, no-op drop).

use std::{
    mem::{align_of, size_of},
    ptr::NonNull,
    rc::Rc,
};

use super::{
    super::containers::ContainerBorrowLease, BorrowHeader, DynamicRefGuard, HeapTempGuard, VmRef,
    VmRefKind,
};

const MUT_BIT: usize = 0b001;
const KIND_MASK: usize = 0b110;
const TAG_MASK: usize = 0b111;
const KIND_STACK: usize = 0b000;
const KIND_DYNAMIC: usize = 0b010;
const KIND_HEAP_TEMP: usize = 0b100;
const KIND_CONTAINER: usize = 0b110;

/// 24-byte inline representation of Rils `&str`.
///
/// Always immutable (`MUT_BIT == 0`). `guard_tagged == 0` denotes a static string literal or
/// host-pinned stack slice with zero drop/clone overhead.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::image) struct VmStrRef {
    pub(in crate::image) ptr: NonNull<u8>,
    pub(in crate::image) len: usize,
    pub(in crate::image) guard_tagged: usize,
}

const _: () = assert!(size_of::<VmStrRef>() == size_of::<usize>() * 3);
const _: () = assert!(align_of::<VmStrRef>() == align_of::<usize>());

impl VmStrRef {
    /// Creates a zero-cost static `&str` reference pointing to pinned program/stack UTF-8 bytes.
    ///
    /// # Safety
    /// The backing bytes of `text` must remain live and immutable for the lifetime of this `VmStrRef`.
    #[inline]
    pub(in crate::image) fn new_static(text: &str) -> Self {
        let ptr = if text.is_empty() {
            NonNull::dangling()
        } else {
            // SAFETY: non-empty `&str` has a non-null pointer.
            unsafe { NonNull::new_unchecked(text.as_ptr().cast_mut()) }
        };
        Self {
            ptr,
            len: text.len(),
            guard_tagged: 0,
        }
    }

    /// Creates a `&str` reference by transferring ownership of a `VmRef`'s lease.
    ///
    /// For stack-backed `VmString` borrows, the lease is upgraded from `self_count` to
    /// `child_count` so any subsequent in-place mutation (`push`/`push_str`/`clear` or
    /// overwrite) is blocked by `BorrowHeader::can_overwrite` while this `&str` is live.
    ///
    /// # Safety
    /// The backing lease in `vm_ref` must be live and owned by the caller (who must clear
    /// its drop bit on success).
    #[inline]
    pub(in crate::image) unsafe fn from_vm_ref(
        text: &str,
        vm_ref: VmRef,
    ) -> Result<Self, &'static str> {
        if let VmRefKind::Stack(header) = vm_ref.kind() {
            unsafe {
                BorrowHeader::inc_child(header)?;
                BorrowHeader::dec_borrow(header);
            }
        }
        Ok(Self::from_str_and_guard(text, vm_ref.guard_tagged))
    }

    /// Creates a `&str` reference backed by an existing guard tag (consuming one lease count).
    #[inline]
    fn from_str_and_guard(text: &str, guard_tagged: usize) -> Self {
        let ptr = if text.is_empty() {
            NonNull::dangling()
        } else {
            // SAFETY: non-empty `&str` has a non-null pointer.
            unsafe { NonNull::new_unchecked(text.as_ptr().cast_mut()) }
        };
        Self {
            ptr,
            len: text.len(),
            guard_tagged: guard_tagged & !MUT_BIT,
        }
    }

    /// Creates a `&str` reference backed by a `DynamicRefGuard` (e.g., bridged `ReferenceValue`).
    #[inline]
    pub(in crate::image) fn new_dynamic(text: &str, guard: Rc<DynamicRefGuard>) -> Self {
        let raw = Rc::into_raw(guard);
        debug_assert_eq!(raw as usize & TAG_MASK, 0);
        Self::from_str_and_guard(text, (raw as usize) | KIND_DYNAMIC)
    }

    /// Returns the borrowed UTF-8 string slice in O(1) without branching on the guard kind.
    ///
    /// # Safety
    /// This `VmStrRef` must still be live (its backing lease has not been dropped).
    #[inline]
    pub(in crate::image) unsafe fn as_str(&self) -> &str {
        if self.len == 0 {
            ""
        } else {
            unsafe {
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                    self.ptr.as_ptr(),
                    self.len,
                ))
            }
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn frame_depth(&self) -> u16 {
        if self.guard_tagged == 0 {
            return BorrowHeader::STATIC_DEPTH;
        }
        unsafe { guard_frame_depth(self.guard_tagged) }
    }

    #[inline]
    pub(in crate::image) unsafe fn clone_ref(&self) -> Result<Self, &'static str> {
        if self.guard_tagged == 0 {
            return Ok(*self);
        }
        unsafe { clone_str_guard(self.guard_tagged)? };
        Ok(*self)
    }

    #[inline]
    pub(in crate::image) unsafe fn drop_ref(&self) {
        if self.guard_tagged != 0 {
            unsafe { drop_str_guard(self.guard_tagged) };
        }
    }

    /// Creates a zero-copy UTF-8 subslice `[start..end]` sharing this `VmStrRef`'s backing lease.
    ///
    /// # Safety
    /// `start <= end <= self.len`, and both `start` and `end` must lie on UTF-8 char boundaries.
    #[inline]
    pub(in crate::image) unsafe fn subslice(
        &self,
        start: usize,
        end: usize,
    ) -> Result<Self, &'static str> {
        debug_assert!(start <= end && end <= self.len);
        if let Some(VmRefKind::Dynamic(guard_ptr)) = self.guard_kind() {
            let guard = unsafe { &*guard_ptr };
            let sliced = Rc::new(
                guard
                    .reference
                    .slice_str(start, end)
                    .map_err(|_| "str subslice out of bounds or not on char boundary")?,
            );
            let next_guard =
                unsafe { DynamicRefGuard::new(sliced, guard.root_depth, guard.root_header)? };
            let new_len = end - start;
            let ptr = if new_len == 0 {
                NonNull::dangling()
            } else {
                unsafe { NonNull::new_unchecked(self.ptr.as_ptr().add(start)) }
            };
            let raw = Rc::into_raw(next_guard);
            debug_assert_eq!(raw as usize & TAG_MASK, 0);
            return Ok(Self {
                ptr,
                len: new_len,
                guard_tagged: (raw as usize) | KIND_DYNAMIC,
            });
        }
        let cloned = unsafe { self.clone_ref()? };
        let new_len = end - start;
        let ptr = if new_len == 0 {
            NonNull::dangling()
        } else {
            unsafe { NonNull::new_unchecked(self.ptr.as_ptr().add(start)) }
        };
        Ok(Self {
            ptr,
            len: new_len,
            guard_tagged: cloned.guard_tagged,
        })
    }

    #[inline]
    pub(in crate::image) fn guard_kind(&self) -> Option<VmRefKind> {
        if self.guard_tagged == 0 {
            None
        } else {
            Some(decode_guard_kind(self.guard_tagged))
        }
    }

    /// Creates a zero-copy read-only `&[u8]` byte slice viewing this `VmStrRef`'s UTF-8 bytes.
    ///
    /// Returns `Ok(None)` only for `Dynamic` bridge guards so callers can fall back to the
    /// bridged native context. Stack-backed `VmString` borrows preserve their `BorrowHeader`
    /// `child_count` lease via a `ContainerBorrowLease`, while static literals use `guard_tagged == 0`.
    #[inline]
    pub(in crate::image) unsafe fn to_byte_slice(self) -> Result<Option<VmSliceRef>, &'static str> {
        if self.guard_tagged == 0 {
            return Ok(Some(VmSliceRef {
                ptr: self.ptr,
                len: self.len,
                guard_tagged: 0,
            }));
        }
        match decode_guard_kind(self.guard_tagged) {
            VmRefKind::Static => Ok(Some(VmSliceRef {
                ptr: self.ptr,
                len: self.len,
                guard_tagged: 0,
            })),
            VmRefKind::Stack(header) => {
                let lease = unsafe { ContainerBorrowLease::new_stack_child(header)? };
                Ok(Some(VmSliceRef::new_container(
                    self.ptr, self.len, lease, false,
                )))
            }
            VmRefKind::HeapTemp(_) | VmRefKind::Container(_) => {
                unsafe { clone_guard(self.guard_tagged)? };
                Ok(Some(VmSliceRef::from_raw_and_guard(
                    self.ptr,
                    self.len,
                    self.guard_tagged,
                    false,
                )))
            }
            VmRefKind::Dynamic(_) => Ok(None),
        }
    }
}

/// 24-byte inline representation of Rils `&[T]` and `&mut [T]`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::image) struct VmSliceRef {
    pub(in crate::image) ptr: NonNull<u8>,
    pub(in crate::image) len: usize,
    pub(in crate::image) guard_tagged: usize,
}

const _: () = assert!(size_of::<VmSliceRef>() == size_of::<usize>() * 3);
const _: () = assert!(align_of::<VmSliceRef>() == align_of::<usize>());

impl VmSliceRef {
    /// Constructs a `VmSliceRef` from a contiguous buffer pointer, element count, and an already-owned
    /// `VmRef`-style `guard_tagged` (adjusting `MUT_BIT` to `mutable`).
    #[inline]
    pub(in crate::image) fn from_raw_and_guard(
        ptr: NonNull<u8>,
        len: usize,
        guard_tagged: usize,
        mutable: bool,
    ) -> Self {
        Self {
            ptr,
            len,
            guard_tagged: (guard_tagged & !MUT_BIT) | usize::from(mutable),
        }
    }

    /// Constructs a `VmSliceRef` backed by a `ContainerBorrowLease` (for `&Vec<T>` / `&mut Vec<T>`).
    #[inline]
    pub(in crate::image) fn new_container(
        ptr: NonNull<u8>,
        len: usize,
        lease: Rc<ContainerBorrowLease>,
        mutable: bool,
    ) -> Self {
        let raw = Rc::into_raw(lease);
        debug_assert_eq!(raw as usize & TAG_MASK, 0);
        Self {
            ptr,
            len,
            guard_tagged: (raw as usize) | KIND_CONTAINER | usize::from(mutable),
        }
    }

    /// Constructs a `VmSliceRef` backed by a `DynamicRefGuard` (bridge fallback).
    #[inline]
    pub(in crate::image) fn new_dynamic(
        len: usize,
        guard: Rc<DynamicRefGuard>,
        mutable: bool,
    ) -> Self {
        let raw = Rc::into_raw(guard);
        debug_assert_eq!(raw as usize & TAG_MASK, 0);
        Self {
            ptr: NonNull::dangling(),
            len,
            guard_tagged: (raw as usize) | KIND_DYNAMIC | usize::from(mutable),
        }
    }

    #[inline]
    pub(in crate::image) fn is_mutable(&self) -> bool {
        (self.guard_tagged & MUT_BIT) != 0
    }

    #[inline]
    pub(in crate::image) fn guard_kind(&self) -> VmRefKind {
        decode_guard_kind(self.guard_tagged)
    }

    #[inline]
    pub(in crate::image) unsafe fn frame_depth(&self) -> u16 {
        if (self.guard_tagged & !TAG_MASK) == 0 {
            return BorrowHeader::STATIC_DEPTH;
        }
        unsafe { guard_frame_depth(self.guard_tagged) }
    }

    #[inline]
    pub(in crate::image) unsafe fn clone_ref(&self) -> Result<Self, &'static str> {
        if (self.guard_tagged & !TAG_MASK) == 0 {
            return Ok(*self);
        }
        unsafe { clone_guard(self.guard_tagged)? };
        Ok(*self)
    }

    #[inline]
    pub(in crate::image) unsafe fn reborrow(&self, mutable: bool) -> Result<Self, &'static str> {
        if mutable && !self.is_mutable() {
            return Err("cannot mutably borrow through an immutable reference");
        }
        let mut cloned = unsafe { self.clone_ref()? };
        cloned.guard_tagged = (cloned.guard_tagged & !MUT_BIT) | usize::from(mutable);
        Ok(cloned)
    }

    #[inline]
    pub(in crate::image) unsafe fn drop_ref(&self) {
        if (self.guard_tagged & !TAG_MASK) != 0 {
            unsafe { drop_guard(self.guard_tagged) };
        }
    }

    /// Creates a zero-copy sub-slice for `start..end` of a direct (non-dynamic) `VmSliceRef`.
    ///
    /// # Safety
    /// `self` must not be `KIND_DYNAMIC`, and `stride` must equal the element layout stride.
    #[inline]
    pub(in crate::image) unsafe fn subslice(
        &self,
        start: usize,
        end: usize,
        stride: usize,
        mutable: bool,
    ) -> Result<Self, String> {
        if mutable && !self.is_mutable() {
            return Err("cannot mutably borrow through an immutable reference".into());
        }
        if start > end {
            return Err(format!("slice index starts at {start} but ends at {end}"));
        }
        if end > self.len {
            return Err(format!(
                "range end index {end} out of range for slice of length {}",
                self.len
            ));
        }
        if (self.guard_tagged & !TAG_MASK) != 0 {
            unsafe { clone_guard(self.guard_tagged) }.map_err(str::to_owned)?;
        }
        let new_len = end - start;
        let new_ptr = if new_len == 0 {
            NonNull::dangling()
        } else {
            unsafe { NonNull::new_unchecked(self.ptr.as_ptr().add(start * stride)) }
        };
        Ok(Self {
            ptr: new_ptr,
            len: new_len,
            guard_tagged: (self.guard_tagged & !MUT_BIT) | usize::from(mutable),
        })
    }

    /// Projects element `index` of a direct (non-dynamic) `VmSliceRef` into a 16-byte `VmRef`.
    ///
    /// # Safety
    /// `self` must not be `KIND_DYNAMIC`, and `stride` must equal the element layout stride.
    #[inline]
    pub(in crate::image) unsafe fn element_vm_ref(
        &self,
        index: usize,
        stride: usize,
        mutable: bool,
    ) -> Result<VmRef, &'static str> {
        if index >= self.len {
            return Err("index out of bounds");
        }
        if mutable && !self.is_mutable() {
            return Err("cannot mutably borrow through an immutable reference");
        }
        unsafe { clone_guard(self.guard_tagged)? };
        let elem_ptr = unsafe { NonNull::new_unchecked(self.ptr.as_ptr().add(index * stride)) };
        Ok(VmRef {
            target: elem_ptr,
            guard_tagged: (self.guard_tagged & !MUT_BIT) | usize::from(mutable),
        })
    }
}

#[inline]
fn decode_guard_kind(guard_tagged: usize) -> VmRefKind {
    let ptr = guard_tagged & !TAG_MASK;
    if ptr == 0 {
        return VmRefKind::Static;
    }
    match guard_tagged & KIND_MASK {
        KIND_STACK => VmRefKind::Stack(ptr as *const BorrowHeader),
        KIND_DYNAMIC => VmRefKind::Dynamic(ptr as *const DynamicRefGuard),
        KIND_HEAP_TEMP => VmRefKind::HeapTemp(ptr as *const HeapTempGuard),
        KIND_CONTAINER => VmRefKind::Container(ptr as *const ContainerBorrowLease),
        _ => unreachable!("invalid fat ref tag"),
    }
}

#[inline]
unsafe fn guard_frame_depth(guard_tagged: usize) -> u16 {
    match decode_guard_kind(guard_tagged) {
        VmRefKind::Static => BorrowHeader::STATIC_DEPTH,
        VmRefKind::Stack(header) => unsafe { (*header).frame_depth() },
        VmRefKind::Dynamic(guard) => unsafe { (*guard).root_depth },
        VmRefKind::HeapTemp(guard) => unsafe { (*guard).frame_depth },
        VmRefKind::Container(lease) => unsafe { (*lease).root_depth },
    }
}

#[inline(never)]
unsafe fn clone_str_guard(guard_tagged: usize) -> Result<(), &'static str> {
    match decode_guard_kind(guard_tagged) {
        VmRefKind::Static => Ok(()),
        VmRefKind::Stack(header) => unsafe { BorrowHeader::inc_child(header) },
        _ => unsafe { clone_guard(guard_tagged) },
    }
}

#[inline(never)]
unsafe fn drop_str_guard(guard_tagged: usize) {
    match decode_guard_kind(guard_tagged) {
        VmRefKind::Static => {}
        VmRefKind::Stack(header) => unsafe { BorrowHeader::dec_child(header) },
        _ => unsafe { drop_guard(guard_tagged) },
    }
}

#[inline(never)]
unsafe fn clone_guard(guard_tagged: usize) -> Result<(), &'static str> {
    match decode_guard_kind(guard_tagged) {
        VmRefKind::Static => Ok(()),
        VmRefKind::Stack(header) => unsafe { BorrowHeader::inc_borrow(header) },
        VmRefKind::Dynamic(guard) => {
            unsafe { Rc::increment_strong_count(guard) };
            Ok(())
        }
        VmRefKind::HeapTemp(guard) => {
            unsafe { Rc::increment_strong_count(guard) };
            Ok(())
        }
        VmRefKind::Container(lease) => {
            unsafe { Rc::increment_strong_count(lease) };
            Ok(())
        }
    }
}

#[inline(never)]
unsafe fn drop_guard(guard_tagged: usize) {
    match decode_guard_kind(guard_tagged) {
        VmRefKind::Static => {}
        VmRefKind::Stack(header) => unsafe { BorrowHeader::dec_borrow(header) },
        VmRefKind::Dynamic(guard) => unsafe { drop(Rc::from_raw(guard)) },
        VmRefKind::HeapTemp(guard) => unsafe { drop(Rc::from_raw(guard)) },
        VmRefKind::Container(lease) => unsafe { drop(Rc::from_raw(lease)) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_str_ref_tracks_child_count_and_blocks_overwrite_until_dropped() {
        let header = BorrowHeader::new(1, 0);
        let text = String::from("hello");
        let header_ptr = &header as *const BorrowHeader;
        let target_ptr = NonNull::from(&text).cast::<u8>();

        unsafe {
            let vm_ref = VmRef::new_stack(target_ptr, header_ptr, false).unwrap();
            assert!(BorrowHeader::can_overwrite(header_ptr));

            let str_ref = VmStrRef::from_vm_ref(text.as_str(), vm_ref).unwrap();
            assert!(!BorrowHeader::can_overwrite(header_ptr));
            assert!(!BorrowHeader::can_move(header_ptr));
            assert_eq!(str_ref.as_str(), "hello");

            let cloned = str_ref.clone_ref().unwrap();
            assert!(!BorrowHeader::can_overwrite(header_ptr));

            str_ref.drop_ref();
            assert!(!BorrowHeader::can_overwrite(header_ptr));

            cloned.drop_ref();
            assert!(BorrowHeader::can_overwrite(header_ptr));
            assert!(BorrowHeader::can_move(header_ptr));
        }
    }
}
