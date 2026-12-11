//! 8-byte `BorrowHeader` and 16-byte `VmRef` for zero-allocation lexical references.

use std::{
    cell::Cell,
    mem::{align_of, size_of},
    ptr::NonNull,
    rc::Rc,
};

mod cells;
mod fat_refs;
pub(in crate::image) use cells::{
    BoundReceiver, CaptureCell, DynamicRefGuard, HeapTempGuard, ModuleSlot, ModuleSlotOrigin,
    ModuleSlots, VmCallable, VmCallableData,
};
pub(in crate::image) use fat_refs::{VmSliceRef, VmStrRef};

/// 8-byte inline borrow tracker placed in linear frame headers, `CaptureCell`, and `ModuleSlot`.
///
/// Bit layout of `state`:
/// - `bits  0..16`: `self_count: u16` (direct live references to this node)
/// - `bits 16..32`: `child_count: u16` (live references to descendants of this node)
/// - `bits 32..48`: `frame_depth: u16` (`0..65534` stack depth, `65535` = static/global)
/// - `bits 48..56`: `parent_delta_neg: u8` (`0` = root; parent is at `-parent_delta_neg` elements)
/// - `bits 56..64`: `flags: u8` (`FLAG_COARSE_LEAF = 1` pins nested projections to this node)
#[repr(C, align(8))]
pub(in crate::image) struct BorrowHeader {
    state: Cell<u64>,
}

const _: () = assert!(size_of::<BorrowHeader>() == 8 && align_of::<BorrowHeader>() == 8);

impl BorrowHeader {
    pub(in crate::image) const STATIC_DEPTH: u16 = u16::MAX;
    const FLAG_COARSE_LEAF: u8 = 1 << 0;

    #[cfg(test)]
    #[inline]
    pub(in crate::image) fn new(frame_depth: u16, parent_delta: i16) -> Self {
        Self::with_coarse(frame_depth, parent_delta, false)
    }

    #[inline]
    pub(in crate::image) fn with_coarse(
        frame_depth: u16,
        parent_delta: i16,
        coarse_leaf: bool,
    ) -> Self {
        debug_assert!(
            parent_delta <= 0 && -parent_delta <= i16::from(u8::MAX),
            "BorrowHeader parent_delta {parent_delta} out of range -255..=0"
        );
        let delta_neg = (-parent_delta) as u8;
        let flags = if coarse_leaf {
            Self::FLAG_COARSE_LEAF
        } else {
            0
        };
        Self {
            state: Cell::new(Self::pack(0, 0, frame_depth, delta_neg, flags)),
        }
    }

    #[inline]
    const fn pack(
        self_count: u16,
        child_count: u16,
        frame_depth: u16,
        parent_delta_neg: u8,
        flags: u8,
    ) -> u64 {
        (self_count as u64)
            | ((child_count as u64) << 16)
            | ((frame_depth as u64) << 32)
            | ((parent_delta_neg as u64) << 48)
            | ((flags as u64) << 56)
    }

    #[inline]
    pub(in crate::image) fn self_count(&self) -> u16 {
        (self.state.get() & 0xFFFF) as u16
    }

    #[inline]
    pub(in crate::image) fn child_count(&self) -> u16 {
        ((self.state.get() >> 16) & 0xFFFF) as u16
    }

    #[inline]
    pub(in crate::image) fn frame_depth(&self) -> u16 {
        ((self.state.get() >> 32) & 0xFFFF) as u16
    }

    #[inline]
    pub(in crate::image) fn parent_delta(&self) -> i16 {
        -(((self.state.get() >> 48) & 0xFF) as i16)
    }

    #[inline]
    pub(in crate::image) fn is_coarse_leaf(&self) -> bool {
        (((self.state.get() >> 56) & 0xFF) as u8 & Self::FLAG_COARSE_LEAF) != 0
    }

    /// Increments `self_count` on `header` and `child_count` on every ancestor.
    ///
    /// # Safety
    /// `header` and every ancestor reachable via `parent_delta` must point to live `BorrowHeader`s
    /// within the same contiguous allocation.
    #[inline]
    pub(in crate::image) unsafe fn inc_borrow(header: *const Self) -> Result<(), &'static str> {
        let node = unsafe { &*header };
        let raw = node.state.get();
        let sc = (raw & 0xFFFF) as u16;
        let next_sc = sc
            .checked_add(1)
            .ok_or("too many active references to place")?;
        let mut cur = header;
        let mut rolled_steps = 0usize;
        // Walk ancestors first so overflow leaves counts unchanged.
        let mut delta = node.parent_delta();
        while delta != 0 {
            cur = unsafe { cur.offset(delta as isize) };
            let anc = unsafe { &*cur };
            let anc_raw = anc.state.get();
            let cc = ((anc_raw >> 16) & 0xFFFF) as u16;
            let Some(next_cc) = cc.checked_add(1) else {
                // Roll back previously incremented ancestors.
                let mut undo = header;
                let mut undo_delta = node.parent_delta();
                for _ in 0..rolled_steps {
                    undo = unsafe { undo.offset(undo_delta as isize) };
                    let a = unsafe { &*undo };
                    let r = a.state.get();
                    let prev_cc = (((r >> 16) & 0xFFFF) as u16) - 1;
                    a.state
                        .set((r & !(0xFFFF_u64 << 16)) | ((prev_cc as u64) << 16));
                    undo_delta = a.parent_delta();
                }
                return Err("too many active descendant references to place");
            };
            anc.state
                .set((anc_raw & !(0xFFFF_u64 << 16)) | ((next_cc as u64) << 16));
            rolled_steps += 1;
            delta = anc.parent_delta();
        }
        node.state.set((raw & !0xFFFF_u64) | (next_sc as u64));
        Ok(())
    }

    /// Decrements `self_count` on `header` and `child_count` on every ancestor.
    ///
    /// # Safety
    /// Must pair 1-to-1 with an earlier `inc_borrow` on the same live `BorrowHeader` tree.
    #[inline]
    pub(in crate::image) unsafe fn dec_borrow(header: *const Self) {
        let node = unsafe { &*header };
        let raw = node.state.get();
        let sc = (raw & 0xFFFF) as u16;
        debug_assert!(sc > 0, "BorrowHeader self_count underflow");
        node.state
            .set((raw & !0xFFFF_u64) | (sc.saturating_sub(1) as u64));
        let mut cur = header;
        let mut delta = node.parent_delta();
        while delta != 0 {
            cur = unsafe { cur.offset(delta as isize) };
            let anc = unsafe { &*cur };
            let anc_raw = anc.state.get();
            let cc = ((anc_raw >> 16) & 0xFFFF) as u16;
            debug_assert!(cc > 0, "BorrowHeader child_count underflow");
            anc.state
                .set((anc_raw & !(0xFFFF_u64 << 16)) | ((cc.saturating_sub(1) as u64) << 16));
            delta = anc.parent_delta();
        }
    }

    /// Increments `child_count` on `header` and all of its ancestors (used by `DynamicRefGuard`).
    ///
    /// # Safety
    /// `header` and all ancestors must be live.
    #[inline]
    pub(in crate::image) unsafe fn inc_child(header: *const Self) -> Result<(), &'static str> {
        let mut cur = header;
        loop {
            let node = unsafe { &*cur };
            let raw = node.state.get();
            let cc = ((raw >> 16) & 0xFFFF) as u16;
            let next_cc = cc
                .checked_add(1)
                .ok_or("too many active descendant references to place")?;
            node.state
                .set((raw & !(0xFFFF_u64 << 16)) | ((next_cc as u64) << 16));
            let delta = node.parent_delta();
            if delta == 0 {
                break;
            }
            cur = unsafe { cur.offset(delta as isize) };
        }
        Ok(())
    }

    /// Decrements `child_count` on `header` and all of its ancestors.
    ///
    /// # Safety
    /// Must pair with `inc_child` on the same live tree.
    #[inline]
    pub(in crate::image) unsafe fn dec_child(header: *const Self) {
        let mut cur = header;
        loop {
            let node = unsafe { &*cur };
            let raw = node.state.get();
            let cc = ((raw >> 16) & 0xFFFF) as u16;
            debug_assert!(cc > 0, "BorrowHeader child_count underflow");
            node.state
                .set((raw & !(0xFFFF_u64 << 16)) | ((cc.saturating_sub(1) as u64) << 16));
            let delta = node.parent_delta();
            if delta == 0 {
                break;
            }
            cur = unsafe { cur.offset(delta as isize) };
        }
    }

    /// Returns `true` iff moving `header` is permitted (no borrows on self, children, or ancestors).
    ///
    /// # Safety
    /// `header` and all ancestors must be live.
    #[inline]
    pub(in crate::image) unsafe fn can_move(header: *const Self) -> bool {
        let node = unsafe { &*header };
        if node.self_count() != 0 || node.child_count() != 0 {
            return false;
        }
        let mut cur = header;
        let mut delta = node.parent_delta();
        while delta != 0 {
            cur = unsafe { cur.offset(delta as isize) };
            let anc = unsafe { &*cur };
            if anc.self_count() != 0 {
                return false;
            }
            delta = anc.parent_delta();
        }
        true
    }

    /// Returns `true` iff overwriting `header` in place is permitted (no borrowed descendants).
    ///
    /// # Safety
    /// `header` must be live.
    #[inline]
    pub(in crate::image) unsafe fn can_overwrite(header: *const Self) -> bool {
        unsafe { &*header }.child_count() == 0
    }

    /// Debug assertion verifying all headers in a popped frame returned to zero counts.
    ///
    /// # Safety
    /// `base..base.add(count)` must point to initialized `BorrowHeader`s.
    #[inline]
    pub(in crate::image) unsafe fn debug_assert_all_zero(base: *const Self, count: usize) {
        #[cfg(debug_assertions)]
        for index in 0..count {
            let h = unsafe { &*base.add(index) };
            debug_assert_eq!(
                h.self_count(),
                0,
                "leaked BorrowHeader[{index}] self_count={}",
                h.self_count()
            );
            debug_assert_eq!(
                h.child_count(),
                0,
                "leaked BorrowHeader[{index}] child_count={}",
                h.child_count()
            );
        }
        #[cfg(not(debug_assertions))]
        let _ = (base, count);
    }
}

/// Discriminant extracted from `VmRef::guard_tagged`.
#[derive(Clone, Copy)]
pub(in crate::image) enum VmRefKind {
    Static,
    Stack(*const BorrowHeader),
    Dynamic(*const DynamicRefGuard),
    HeapTemp(*const HeapTempGuard),
    Container(*const super::containers::ContainerBorrowLease),
}

/// 16-byte lexical reference stored directly inline in linear VM stack frames and aggregates.
///
/// Managed explicitly via static drop-flag bitmaps (`clone_ref` / `drop_ref`), so it
/// deliberately implements `Copy` as raw bytes without an automatic Rust `Drop` impl.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::image) struct VmRef {
    pub(in crate::image) target: NonNull<u8>,
    pub(in crate::image) guard_tagged: usize,
}

const _: () = assert!(size_of::<VmRef>() == size_of::<usize>() * 2);
const _: () = assert!(align_of::<VmRef>() == align_of::<usize>());

impl VmRef {
    const MUT_BIT: usize = 0b001;
    const KIND_MASK: usize = 0b110;
    const TAG_MASK: usize = 0b111;
    const KIND_STACK: usize = 0b000;
    const KIND_DYNAMIC: usize = 0b010;
    const KIND_HEAP_TEMP: usize = 0b100;
    const KIND_CONTAINER: usize = 0b110;

    /// Creates a zero-cost static immutable reference (`guard_tagged == 0`, `STATIC_DEPTH`).
    #[inline]
    pub(in crate::image) const fn new_static(target: NonNull<u8>) -> Self {
        Self {
            target,
            guard_tagged: 0,
        }
    }

    /// Creates a zero-allocation stack/capture/module reference and increments its `BorrowHeader`.
    ///
    /// # Safety
    /// `header` must be 8-byte aligned and outlive this `VmRef`.
    #[inline]
    pub(in crate::image) unsafe fn new_stack(
        target: NonNull<u8>,
        header: *const BorrowHeader,
        mutable: bool,
    ) -> Result<Self, &'static str> {
        debug_assert_eq!(header as usize & Self::TAG_MASK, 0);
        unsafe { BorrowHeader::inc_borrow(header)? };
        Ok(Self {
            target,
            guard_tagged: (header as usize) | Self::KIND_STACK | usize::from(mutable),
        })
    }

    /// Creates a reference backed by a dynamic `ReferenceValue` / slice guard.
    #[inline]
    pub(in crate::image) fn new_dynamic(guard: Rc<DynamicRefGuard>, mutable: bool) -> Self {
        let raw = Rc::into_raw(guard);
        debug_assert_eq!(raw as usize & Self::TAG_MASK, 0);
        Self {
            target: NonNull::dangling(),
            guard_tagged: (raw as usize) | Self::KIND_DYNAMIC | usize::from(mutable),
        }
    }

    /// Creates a reference backed by an `Rc<HeapTempGuard>` (loop temporary escape fallback).
    #[inline]
    pub(in crate::image) fn new_heap_temp(
        target: NonNull<u8>,
        guard: Rc<HeapTempGuard>,
        mutable: bool,
    ) -> Self {
        let raw = Rc::into_raw(guard);
        debug_assert_eq!(raw as usize & Self::TAG_MASK, 0);
        Self {
            target,
            guard_tagged: (raw as usize) | Self::KIND_HEAP_TEMP | usize::from(mutable),
        }
    }

    /// Creates a direct raw-pointer reference into a VM collection backed by `ContainerBorrowLease`.
    #[inline]
    pub(in crate::image) fn new_container(
        target: NonNull<u8>,
        lease: Rc<super::containers::ContainerBorrowLease>,
        mutable: bool,
    ) -> Self {
        let raw = Rc::into_raw(lease);
        debug_assert_eq!(raw as usize & Self::TAG_MASK, 0);
        Self {
            target,
            guard_tagged: (raw as usize) | Self::KIND_CONTAINER | usize::from(mutable),
        }
    }

    #[inline]
    pub(in crate::image) fn is_mutable(&self) -> bool {
        (self.guard_tagged & Self::MUT_BIT) != 0
    }

    #[inline]
    pub(in crate::image) fn kind(&self) -> VmRefKind {
        let ptr = self.guard_tagged & !Self::TAG_MASK;
        if ptr == 0 {
            return VmRefKind::Static;
        }
        match self.guard_tagged & Self::KIND_MASK {
            Self::KIND_STACK => VmRefKind::Stack(ptr as *const BorrowHeader),
            Self::KIND_DYNAMIC => VmRefKind::Dynamic(ptr as *const DynamicRefGuard),
            Self::KIND_HEAP_TEMP => VmRefKind::HeapTemp(ptr as *const HeapTempGuard),
            Self::KIND_CONTAINER => {
                VmRefKind::Container(ptr as *const super::containers::ContainerBorrowLease)
            }
            _ => unreachable!("invalid VmRef tag"),
        }
    }

    /// Returns the lexical frame depth of the referenced root (`u16::MAX` for static storage).
    #[inline]
    pub(in crate::image) unsafe fn frame_depth(&self) -> u16 {
        match self.kind() {
            VmRefKind::Static => BorrowHeader::STATIC_DEPTH,
            VmRefKind::Stack(header) => unsafe { (*header).frame_depth() },
            VmRefKind::Dynamic(guard) => unsafe { (*guard).root_depth },
            VmRefKind::HeapTemp(guard) => unsafe { (*guard).frame_depth },
            VmRefKind::Container(lease) => unsafe { (*lease).root_depth },
        }
    }

    /// Duplicates this `VmRef`, bumping its borrow header or `Rc` guard refcount.
    #[inline]
    pub(in crate::image) unsafe fn clone_ref(&self) -> Result<Self, &'static str> {
        match self.kind() {
            VmRefKind::Static => Ok(*self),
            VmRefKind::Stack(header) => {
                unsafe { BorrowHeader::inc_borrow(header)? };
                Ok(*self)
            }
            VmRefKind::Dynamic(guard) => {
                unsafe { Rc::increment_strong_count(guard) };
                Ok(*self)
            }
            VmRefKind::HeapTemp(guard) => {
                unsafe { Rc::increment_strong_count(guard) };
                Ok(*self)
            }
            VmRefKind::Container(lease) => {
                unsafe { Rc::increment_strong_count(lease) };
                Ok(*self)
            }
        }
    }

    /// Reborrows this `VmRef` with `mutable` (downgrade allowed; upgrade rejected).
    #[inline]
    pub(in crate::image) unsafe fn reborrow(&self, mutable: bool) -> Result<Self, &'static str> {
        if mutable && !self.is_mutable() {
            return Err("cannot mutably borrow through an immutable reference");
        }
        let mut cloned = unsafe { self.clone_ref()? };
        cloned.guard_tagged = (cloned.guard_tagged & !Self::MUT_BIT) | usize::from(mutable);
        Ok(cloned)
    }

    /// Projects a field/variant/element inside a direct stack/capture/heap-temp `VmRef`
    /// with zero heap allocation.
    #[inline]
    pub(in crate::image) unsafe fn project_direct(
        &self,
        byte_offset: u32,
        header_delta: u16,
        mutable: bool,
    ) -> Result<Self, &'static str> {
        let effective_mut = self.is_mutable() && mutable;
        let next_target =
            unsafe { NonNull::new_unchecked(self.target.as_ptr().add(byte_offset as usize)) };
        match self.kind() {
            VmRefKind::Static => Ok(Self::new_static(next_target)),
            VmRefKind::Stack(header) => {
                let next_header = if unsafe { (*header).is_coarse_leaf() } {
                    header
                } else {
                    unsafe { header.add(header_delta as usize) }
                };
                unsafe { Self::new_stack(next_target, next_header, effective_mut) }
            }
            VmRefKind::HeapTemp(guard) => {
                unsafe { Rc::increment_strong_count(guard) };
                Ok(Self {
                    target: next_target,
                    guard_tagged: (guard as usize)
                        | Self::KIND_HEAP_TEMP
                        | usize::from(effective_mut),
                })
            }
            VmRefKind::Container(lease) => {
                unsafe { Rc::increment_strong_count(lease) };
                Ok(Self {
                    target: next_target,
                    guard_tagged: (lease as usize)
                        | Self::KIND_CONTAINER
                        | usize::from(effective_mut),
                })
            }
            VmRefKind::Dynamic(_) => Err("cannot direct-project a dynamic reference"),
        }
    }

    /// Releases this `VmRef`, decrementing its `BorrowHeader` or `Rc` guard.
    #[inline]
    pub(in crate::image) unsafe fn drop_ref(&self) {
        match self.kind() {
            VmRefKind::Static => {}
            VmRefKind::Stack(header) => unsafe { BorrowHeader::dec_borrow(header) },
            VmRefKind::Dynamic(guard) => unsafe {
                drop(Rc::from_raw(guard));
            },
            VmRefKind::HeapTemp(guard) => unsafe {
                drop(Rc::from_raw(guard));
            },
            VmRefKind::Container(lease) => unsafe {
                drop(Rc::from_raw(lease));
            },
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn stack_header(&self) -> Option<*const BorrowHeader> {
        match self.kind() {
            VmRefKind::Stack(header) => Some(header),
            VmRefKind::HeapTemp(guard) => Some(unsafe { (*guard).headers.as_ptr() }),
            VmRefKind::Static | VmRefKind::Dynamic(_) | VmRefKind::Container(_) => None,
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn container_lease(
        &self,
    ) -> Option<&super::containers::ContainerBorrowLease> {
        match self.kind() {
            VmRefKind::Container(lease) => Some(unsafe { &*lease }),
            _ => None,
        }
    }

    #[inline]
    pub(in crate::image) unsafe fn dynamic_guard(&self) -> Option<&DynamicRefGuard> {
        match self.kind() {
            VmRefKind::Dynamic(guard) => Some(unsafe { &*guard }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrow_header_tracks_tree_counts_and_permissions() {
        let headers = [
            BorrowHeader::new(3, 0),
            BorrowHeader::new(3, -1),
            BorrowHeader::new(3, -2),
        ];
        let root = headers.as_ptr();
        let field_a = unsafe { root.add(1) };
        let field_b = unsafe { root.add(2) };
        let mut dummy = 0u64;
        let ptr = NonNull::from(&mut dummy).cast::<u8>();

        let r1 = unsafe { VmRef::new_stack(ptr, field_a, true).unwrap() };
        let r2 = unsafe { r1.clone_ref().unwrap() };
        assert_eq!(headers[1].self_count(), 2);
        assert_eq!(headers[0].child_count(), 2);
        assert_eq!(headers[2].self_count(), 0);
        assert!(unsafe { !BorrowHeader::can_move(root) });
        assert!(unsafe { !BorrowHeader::can_overwrite(root) });
        assert!(unsafe { !BorrowHeader::can_move(field_a) });
        assert!(unsafe { BorrowHeader::can_overwrite(field_a) });
        assert!(unsafe { BorrowHeader::can_move(field_b) });
        assert!(unsafe { BorrowHeader::can_overwrite(field_b) });
        assert_eq!(unsafe { r1.frame_depth() }, 3);

        let r_shared = unsafe { r1.reborrow(false).unwrap() };
        assert!(!r_shared.is_mutable());
        assert!(unsafe { r_shared.reborrow(true).is_err() });

        unsafe {
            r_shared.drop_ref();
            r2.drop_ref();
            r1.drop_ref();
            BorrowHeader::debug_assert_all_zero(root, headers.len());
        }
    }
}
