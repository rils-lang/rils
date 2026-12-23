//! Heap-backed storage cells for closure captures, module globals, dynamic borrows, and callables.

use std::{
    alloc::{Layout, alloc, dealloc},
    cell::{Cell, UnsafeCell},
    ptr::NonNull,
    rc::Rc,
};

use rils_execution::value::{
    ReferenceValue,
    callable::{CallTarget, CallableKind, InvocationState},
};
use rils_native::LayoutId;

use super::BorrowHeader;
use crate::{
    image::{BytecodeError, LayoutTable, Span, raw_ops},
    types::Type,
};

fn alloc_raw_storage(
    layout_id: LayoutId,
    layouts: &LayoutTable,
    span: Span,
) -> Result<(NonNull<u8>, Option<Layout>), BytecodeError> {
    let vm_layout = layouts.get(layout_id);
    if vm_layout.size == 0 {
        return Ok((NonNull::dangling(), None));
    }
    let alloc_layout =
        Layout::from_size_align(vm_layout.size as usize, usize::from(vm_layout.align))
            .map_err(|_| BytecodeError::new("storage layout overflow", span))?;
    // SAFETY: `alloc_layout.size() > 0` and alignment is a valid power of two.
    let raw = unsafe { alloc(alloc_layout) };
    let data = NonNull::new(raw)
        .ok_or_else(|| BytecodeError::new("failed to allocate storage cell", span))?;
    Ok((data, Some(alloc_layout)))
}

fn build_headers(layout_id: LayoutId, layouts: &LayoutTable, depth: u16) -> Box<[BorrowHeader]> {
    let mut specs = Vec::with_capacity(usize::from(layouts.get(layout_id).borrow_nodes));
    layouts.populate_borrow_node_specs(layout_id, &mut specs);
    specs
        .into_iter()
        .map(|spec| BorrowHeader::with_coarse(depth, spec.parent_delta, spec.coarse_leaf))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Guard for references pointing into `Value`-backed dynamic containers (`Vec`, `HashMap`, `Box`,
/// `RefCell`, `&[T]` slices) while retaining the owning container's lexical depth and root borrow.
#[repr(align(8))]
pub(in crate::image) struct DynamicRefGuard {
    pub(in crate::image) reference: Rc<ReferenceValue>,
    pub(in crate::image) root_depth: u16,
    pub(in crate::image) root_header: Option<*const BorrowHeader>,
}

impl DynamicRefGuard {
    /// Creates a `DynamicRefGuard`, optionally incrementing `root_header.child_count` until drop.
    ///
    /// # Safety
    /// If `root_header` is `Some(h)`, `h` must remain live for the entire lifetime of this guard.
    pub(in crate::image) unsafe fn new(
        reference: Rc<ReferenceValue>,
        root_depth: u16,
        root_header: Option<*const BorrowHeader>,
    ) -> Result<Rc<Self>, &'static str> {
        if let Some(header) = root_header {
            unsafe { BorrowHeader::inc_child(header)? };
        }
        Ok(Rc::new(Self {
            reference,
            root_depth,
            root_header,
        }))
    }
}

impl Drop for DynamicRefGuard {
    fn drop(&mut self) {
        if let Some(header) = self.root_header {
            // SAFETY: guaranteed by `DynamicRefGuard::new`.
            unsafe { BorrowHeader::dec_child(header) };
        }
    }
}

/// Rare fallback guard when a `BorrowTemporary` in a loop still has a live reference from a
/// previous iteration; owns the moved temporary raw bytes on the heap until all references drop.
#[repr(align(8))]
pub(in crate::image) struct HeapTempGuard {
    pub(in crate::image) data: NonNull<u8>,
    alloc_layout: Option<Layout>,
    pub(in crate::image) layout_id: LayoutId,
    layouts: Rc<LayoutTable>,
    pub(in crate::image) frame_depth: u16,
    pub(in crate::image) headers: Box<[BorrowHeader]>,
    drop_flags: Box<[Cell<u64>]>,
}

impl HeapTempGuard {
    /// Allocates a `HeapTempGuard` and copies `size` initialized bytes from `src` (moving ownership).
    ///
    /// # Safety
    /// `src` must hold a fully initialized value of `layout_id`; ownership transfers into the guard.
    pub(in crate::image) unsafe fn from_moved(
        src: *const u8,
        layout_id: LayoutId,
        layouts: Rc<LayoutTable>,
        frame_depth: u16,
        span: Span,
    ) -> Result<Rc<Self>, BytecodeError> {
        let (data, alloc_layout) = alloc_raw_storage(layout_id, &layouts, span)?;
        let vm_layout = layouts.get(layout_id);
        if vm_layout.size > 0 {
            unsafe { std::ptr::copy_nonoverlapping(src, data.as_ptr(), vm_layout.size as usize) };
        }
        let words = usize::from(vm_layout.drop_bits.div_ceil(64));
        let mut raw_flags = vec![0u64; words];
        if vm_layout.drop_bits > 0 {
            unsafe { raw_ops::bits_set_range(raw_flags.as_mut_ptr(), 0, vm_layout.drop_bits) };
        }
        let drop_flags = raw_flags
            .into_iter()
            .map(Cell::new)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let headers = build_headers(layout_id, &layouts, frame_depth);
        Ok(Rc::new(Self {
            data,
            alloc_layout,
            layout_id,
            layouts,
            frame_depth,
            headers,
            drop_flags,
        }))
    }
}

impl Drop for HeapTempGuard {
    fn drop(&mut self) {
        let mut flags: Vec<u64> = self.drop_flags.iter().map(Cell::get).collect();
        if !flags.is_empty() {
            unsafe {
                raw_ops::drop_in_place(
                    self.data.as_ptr(),
                    self.layout_id,
                    flags.as_mut_ptr(),
                    0,
                    &self.layouts,
                );
            }
        }
        if let Some(layout) = self.alloc_layout {
            unsafe { dealloc(self.data.as_ptr(), layout) };
        }
    }
}

/// Heap-allocated cell for a local variable captured by one or more nested closures.
///
/// Payloads up to 16 bytes (`align <= 8`), single-node `BorrowHeader`s, and `<= 64` drop bits
/// live inline inside the cell (1 heap allocation instead of 4 for scalar/small captures).
pub(in crate::image) struct CaptureCell {
    inline_storage: UnsafeCell<[u64; 2]>,
    heap_data: Option<(NonNull<u8>, Layout)>,
    pub(in crate::image) layout_id: LayoutId,
    layouts: Rc<LayoutTable>,
    pub(in crate::image) mutable: bool,
    pub(in crate::image) initialized: Cell<bool>,
    inline_header: BorrowHeader,
    extra_headers: Option<Box<[BorrowHeader]>>,
    inline_drop_flag: Cell<u64>,
    extra_drop_flags: Option<Box<[Cell<u64>]>>,
}

impl CaptureCell {
    pub(in crate::image) fn new_uninitialized(
        layout_id: LayoutId,
        layouts: Rc<LayoutTable>,
        mutable: bool,
        frame_depth: u16,
        span: Span,
    ) -> Result<Rc<Self>, BytecodeError> {
        let vm_layout = layouts.get(layout_id);
        let heap_data = if vm_layout.size == 0 || (vm_layout.size <= 16 && vm_layout.align <= 8) {
            None
        } else {
            let (ptr, layout) = alloc_raw_storage(layout_id, &layouts, span)?;
            layout.map(|l| (ptr, l))
        };
        let words = usize::from(vm_layout.drop_bits.div_ceil(64));
        let extra_drop_flags = if words <= 1 {
            None
        } else {
            Some(
                (0..words)
                    .map(|_| Cell::new(0u64))
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            )
        };
        let (inline_header, extra_headers) = if vm_layout.borrow_nodes <= 1 {
            let mut specs = Vec::with_capacity(1);
            layouts.populate_borrow_node_specs(layout_id, &mut specs);
            let spec = specs[0];
            (
                BorrowHeader::with_coarse(frame_depth, spec.parent_delta, spec.coarse_leaf),
                None,
            )
        } else {
            (
                BorrowHeader::with_coarse(frame_depth, 0, false),
                Some(build_headers(layout_id, &layouts, frame_depth)),
            )
        };
        Ok(Rc::new(Self {
            inline_storage: UnsafeCell::new([0u64; 2]),
            heap_data,
            layout_id,
            layouts,
            mutable,
            initialized: Cell::new(false),
            inline_header,
            extra_headers,
            inline_drop_flag: Cell::new(0),
            extra_drop_flags,
        }))
    }

    #[inline(always)]
    pub(in crate::image) fn data_ptr(&self) -> *mut u8 {
        match self.heap_data {
            Some((ptr, _)) => ptr.as_ptr(),
            None => self.inline_storage.get().cast::<u8>(),
        }
    }

    #[inline(always)]
    pub(in crate::image) fn drop_flags_ptr(&self) -> *mut u64 {
        // `Cell<u64>` is `#[repr(transparent)]` over `u64`.
        match self.extra_drop_flags.as_deref() {
            Some(flags) => flags.as_ptr() as *mut u64,
            None => self.inline_drop_flag.as_ptr(),
        }
    }

    #[inline(always)]
    pub(in crate::image) fn header_ptr(&self) -> *const BorrowHeader {
        match self.extra_headers.as_deref() {
            Some(headers) => headers.as_ptr(),
            None => &self.inline_header as *const BorrowHeader,
        }
    }

    #[inline(always)]
    pub(in crate::image) fn inline_data_ptr(&self) -> *mut u8 {
        debug_assert!(self.heap_data.is_none());
        self.inline_storage.get().cast::<u8>()
    }

    #[inline(always)]
    pub(in crate::image) fn inline_header_ptr(&self) -> *const BorrowHeader {
        debug_assert!(self.extra_headers.is_none());
        &self.inline_header as *const BorrowHeader
    }
}

impl Drop for CaptureCell {
    fn drop(&mut self) {
        let drop_bits = self.layouts.get(self.layout_id).drop_bits;
        if drop_bits > 0 {
            unsafe {
                raw_ops::drop_in_place(
                    self.data_ptr(),
                    self.layout_id,
                    self.drop_flags_ptr(),
                    0,
                    &self.layouts,
                );
            }
        }
        if let Some((ptr, layout)) = self.heap_data {
            unsafe { dealloc(ptr.as_ptr(), layout) };
        }
    }
}

/// Origin of a module-level storage slot, governing move/clone rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::image) enum ModuleSlotOrigin {
    Local,
    Constant,
    Static,
}

/// Shared table of module-level `const` / `static` / `static mut` slots owned by a `VmInstance`.
pub(in crate::image) type ModuleSlots = Rc<std::cell::RefCell<Vec<Option<Rc<ModuleSlot>>>>>;

/// Stable module-level `const` / `static` / `static mut` slot owned by a `VmInstance`.
pub(in crate::image) struct ModuleSlot {
    pub(in crate::image) data: NonNull<u8>,
    alloc_layout: Option<Layout>,
    pub(in crate::image) layout_id: LayoutId,
    layouts: Rc<LayoutTable>,
    pub(in crate::image) mutable: bool,
    pub(in crate::image) origin: ModuleSlotOrigin,
    pub(in crate::image) initialized: Cell<bool>,
    pub(in crate::image) headers: Box<[BorrowHeader]>,
    drop_flags: Box<[Cell<u64>]>,
}

impl ModuleSlot {
    pub(in crate::image) fn new_uninitialized(
        layout_id: LayoutId,
        layouts: Rc<LayoutTable>,
        mutable: bool,
        origin: ModuleSlotOrigin,
        span: Span,
    ) -> Result<Rc<Self>, BytecodeError> {
        let (data, alloc_layout) = alloc_raw_storage(layout_id, &layouts, span)?;
        let vm_layout = layouts.get(layout_id);
        let words = usize::from(vm_layout.drop_bits.div_ceil(64));
        let drop_flags = (0..words)
            .map(|_| Cell::new(0u64))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let headers = build_headers(layout_id, &layouts, BorrowHeader::STATIC_DEPTH);
        Ok(Rc::new(Self {
            data,
            alloc_layout,
            layout_id,
            layouts,
            mutable,
            origin,
            initialized: Cell::new(false),
            headers,
            drop_flags,
        }))
    }

    #[inline]
    pub(in crate::image) fn header_ptr(&self) -> *const BorrowHeader {
        self.headers.as_ptr()
    }

    #[inline]
    pub(in crate::image) fn drop_flags_ptr(&self) -> *mut u64 {
        // `Cell<u64>` is `#[repr(transparent)]` over `u64`.
        self.drop_flags.as_ptr() as *mut u64
    }
}

impl Drop for ModuleSlot {
    fn drop(&mut self) {
        if !self.drop_flags.is_empty() {
            unsafe {
                raw_ops::drop_in_place(
                    self.data.as_ptr(),
                    self.layout_id,
                    self.drop_flags_ptr(),
                    0,
                    &self.layouts,
                );
            }
        }
        if let Some(layout) = self.alloc_layout {
            unsafe { dealloc(self.data.as_ptr(), layout) };
        }
    }
}

/// Owned or borrowed bound receiver stored inside a method value (`BindMethod`).
pub(in crate::image) struct BoundReceiver {
    pub(in crate::image) data: NonNull<u8>,
    alloc_layout: Option<Layout>,
    pub(in crate::image) layout_id: LayoutId,
    layouts: Rc<LayoutTable>,
    drop_flags: Box<[Cell<u64>]>,
}

impl BoundReceiver {
    /// Moves an initialized value from `src` into a heap-owned `BoundReceiver`.
    ///
    /// # Safety
    /// `src` must hold a fully initialized value of `layout_id`.
    pub(in crate::image) unsafe fn from_moved(
        src: *const u8,
        layout_id: LayoutId,
        layouts: Rc<LayoutTable>,
        span: Span,
    ) -> Result<Self, BytecodeError> {
        let (data, alloc_layout) = alloc_raw_storage(layout_id, &layouts, span)?;
        let vm_layout = layouts.get(layout_id);
        if vm_layout.size > 0 {
            unsafe { std::ptr::copy_nonoverlapping(src, data.as_ptr(), vm_layout.size as usize) };
        }
        let words = usize::from(vm_layout.drop_bits.div_ceil(64));
        let mut raw_flags = vec![0u64; words];
        if vm_layout.drop_bits > 0 {
            unsafe { raw_ops::bits_set_range(raw_flags.as_mut_ptr(), 0, vm_layout.drop_bits) };
        }
        let drop_flags = raw_flags
            .into_iter()
            .map(Cell::new)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Ok(Self {
            data,
            alloc_layout,
            layout_id,
            layouts,
            drop_flags,
        })
    }

    #[inline]
    pub(in crate::image) fn is_copy(&self) -> bool {
        self.layouts.get(self.layout_id).is_copy()
    }

    #[inline]
    pub(in crate::image) fn drop_flags_ptr(&self) -> *mut u64 {
        self.drop_flags.as_ptr() as *mut u64
    }
}

impl Drop for BoundReceiver {
    fn drop(&mut self) {
        if !self.drop_flags.is_empty() {
            unsafe {
                raw_ops::drop_in_place(
                    self.data.as_ptr(),
                    self.layout_id,
                    self.drop_flags_ptr(),
                    0,
                    &self.layouts,
                );
            }
        }
        if let Some(layout) = self.alloc_layout {
            unsafe { dealloc(self.data.as_ptr(), layout) };
        }
    }
}

/// Heap descriptor backing an 8-byte inline `VmCallable` handle.
pub(in crate::image) struct VmCallableData {
    pub(in crate::image) capability: CallableKind,
    pub(in crate::image) invocation: InvocationState,
    pub(in crate::image) function: usize,
    pub(in crate::image) name: String,
    pub(in crate::image) parameter_count: usize,
    pub(in crate::image) signature: Type,
    pub(in crate::image) captures: Box<[Rc<CaptureCell>]>,
    pub(in crate::image) bound_receiver: Option<BoundReceiver>,
}

/// 8-byte inline callable handle stored in linear VM frames for `Type::Function`.
#[repr(transparent)]
#[derive(Clone)]
pub(in crate::image) struct VmCallable(pub(in crate::image) Rc<VmCallableData>);

const _: () = assert!(std::mem::size_of::<VmCallable>() == std::mem::size_of::<usize>());

impl VmCallable {
    #[inline]
    pub(in crate::image) fn is_copy(&self) -> bool {
        self.effective_capability().is_repeatable()
            && self
                .0
                .bound_receiver
                .as_ref()
                .is_none_or(BoundReceiver::is_copy)
    }

    #[inline]
    pub(in crate::image) fn effective_capability(&self) -> CallableKind {
        if self.0.bound_receiver.as_ref().is_some_and(|r| !r.is_copy()) {
            CallableKind::Once
        } else {
            self.0.capability
        }
    }
}

impl CallTarget for VmCallableData {
    fn capability(&self) -> CallableKind {
        if self.bound_receiver.as_ref().is_some_and(|r| !r.is_copy()) {
            CallableKind::Once
        } else {
            self.capability
        }
    }

    fn is_copy(&self) -> bool {
        self.bound_receiver
            .as_ref()
            .is_none_or(BoundReceiver::is_copy)
    }

    fn signature(&self) -> Option<Type> {
        Some(self.signature.clone())
    }

    fn description(&self) -> String {
        format!("<fn {}>", self.name)
    }
}
