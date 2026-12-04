//! Raw linear-slot ABI shared by the bytecode VM, standard library, and typed Rust host adapters.

use std::{any::Any, fmt};

use rils_syntax::format::FormatSpec;

use crate::LayoutId;

/// Pointer and static layout metadata for a single argument slot on a linear VM stack frame.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RawSlot {
    pub ptr: *mut u8,
    pub layout_id: LayoutId,
    pub is_ref: bool,
}

/// Compact runtime view of a resolved [`LayoutId`] exposed across the raw native ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawLayoutView {
    pub size: u32,
    pub align: u16,
    pub is_copy: bool,
    pub needs_drop: bool,
    pub contains_refs: bool,
}

/// Structured error returned by raw native stubs and typed host callbacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawNativeError {
    pub message: String,
}

impl RawNativeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl From<String> for RawNativeError {
    fn from(message: String) -> Self {
        Self { message }
    }
}

impl From<&str> for RawNativeError {
    fn from(message: &str) -> Self {
        Self {
            message: message.to_owned(),
        }
    }
}

impl fmt::Display for RawNativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RawNativeError {}

/// Uniform zero-boxing vtable for raw VM iterator cursors (`for` loops and explicit `.next()`).
#[derive(Clone, Copy, Debug)]
pub struct RawCursorVTable {
    /// Advances the cursor at `cursor_ptr`, writing the next yielded item directly into
    /// uninitialized `dst_ptr` and returning `Ok(true)`, or returning `Ok(false)` when exhausted.
    ///
    /// # Safety
    /// `cursor_ptr` must point to a valid cursor state matching this vtable; `dst_ptr` must point
    /// to properly aligned uninitialized storage sized for the cursor's yielded item layout.
    pub next_into_slot: unsafe fn(cursor_ptr: *mut u8, dst_ptr: *mut u8) -> Result<bool, String>,
    /// Drops the cursor state stored at `cursor_ptr`.
    ///
    /// # Safety
    /// `cursor_ptr` must point to an initialized cursor state matching this vtable and must not
    /// be dropped twice.
    pub drop_cursor: unsafe fn(cursor_ptr: *mut u8),
}

/// Callback writing element `index` into aligned uninitialized destination `dst`.
pub type RawVecElemWriter<'a> =
    &'a mut dyn FnMut(usize, *mut u8, &mut dyn RawVmContext) -> Result<(), String>;

/// Callback reading and consuming one initialized element from `src`.
pub type RawVecElemReader<'a> =
    &'a mut dyn FnMut(*mut u8, &mut dyn RawVmContext) -> Result<(), String>;

/// Callback borrowing one initialized element from `src` without consuming ownership.
pub type RawVecElemRefReader<'a> =
    &'a mut dyn FnMut(*const u8, &mut dyn RawVmContext) -> Result<(), String>;

/// VM services exposed to raw native stubs and re-entrant host/stdlib callbacks.
pub trait RawVmContext {
    /// Returns target-platform size, alignment, and ownership flags for `id`.
    fn layout_view(&self, id: LayoutId) -> RawLayoutView;

    /// Resolves a stack/container `VmRef` slot at `ref_ptr` to its underlying raw target pointer,
    /// returning `None` for legacy dynamic `ReferenceValue` references.
    ///
    /// # Safety
    /// `ref_ptr` must point to an initialized `VmRef`.
    unsafe fn deref_vm_ref(&self, ref_ptr: *const u8) -> Option<*mut u8>;

    /// Verifies that no lexical reference inside `value_ptr` (`value_layout`) escapes the
    /// lifetime of the destination referenced by `target_ref_ptr`.
    ///
    /// # Safety
    /// `value_ptr` must point to an initialized value of `value_layout`, and `target_ref_ptr`
    /// must point to an initialized `VmRef`.
    unsafe fn check_ref_escape(
        &self,
        value_ptr: *const u8,
        value_layout: LayoutId,
        target_ref_ptr: *const u8,
    ) -> Result<(), RawNativeError>;

    /// Re-entrantly invokes bytecode function `fn_id` on the active VM stack, writing its return
    /// value directly into `ret`.
    ///
    /// # Safety
    /// Every [`RawSlot`] in `args` must point to an initialized value matching the callee's
    /// parameter layout, and `ret` must point to uninitialized aligned storage for `ret_layout`.
    unsafe fn call_fn_reentrant(
        &mut self,
        fn_id: u32,
        args: &[RawSlot],
        ret: *mut u8,
        ret_layout: LayoutId,
    ) -> Result<(), RawNativeError>;

    /// Re-entrantly invokes a Rils callable (`VmCallable` at `callable_ptr`) on the active VM
    /// stack, writing its return value directly into `ret`.
    ///
    /// # Safety
    /// `callable_ptr` must point to an initialized `VmCallable`; `args` and `ret` must match the
    /// callable's parameter and return layouts.
    unsafe fn call_callable_reentrant(
        &mut self,
        callable_ptr: *const u8,
        args: &[RawSlot],
        ret: *mut u8,
        ret_layout: LayoutId,
    ) -> Result<(), RawNativeError>;

    /// Writes output text through the VM's configured output sink.
    fn write_output(&self, text: &str, newline: bool) -> Result<(), RawNativeError>;

    /// Formats a raw slot value according to `spec`.
    ///
    /// # Safety
    /// `value_ptr` must point to an initialized value of `layout`.
    unsafe fn format_value(
        &mut self,
        value_ptr: *const u8,
        layout: LayoutId,
        spec: &FormatSpec,
    ) -> Result<String, RawNativeError>;

    /// Returns `(item_layout, item_offset)` when `id` is an `Option<T>` layout.
    fn option_layout(&self, _id: LayoutId) -> Option<(LayoutId, u32)> {
        None
    }

    /// Returns `(ok_layout, err_layout, payload_offset)` when `id` is a `Result<T, E>` layout.
    fn result_layout(&self, _id: LayoutId) -> Option<(LayoutId, LayoutId, u32)> {
        None
    }

    /// Returns `(field_layout, field_offset)` for field `index` when `id` is a tuple layout.
    fn tuple_field_layout(&self, _id: LayoutId, _index: usize) -> Option<(LayoutId, u32)> {
        None
    }

    /// Returns the number of declared fields when `id` is a record (`struct`) layout.
    fn record_field_count(&self, _id: LayoutId) -> Option<usize> {
        None
    }

    /// Returns `(field_layout, field_offset)` for field `name` when `id` is a record (`struct`)
    /// layout.
    fn record_field_layout(&self, _id: LayoutId, _name: &str) -> Option<(LayoutId, u32)> {
        None
    }

    /// Returns `(elem_layout, length, stride)` when `id` is a fixed-size array (`[T; N]`) layout.
    fn array_layout(&self, _id: LayoutId) -> Option<(LayoutId, usize, u32)> {
        None
    }

    /// Returns the element `LayoutId` when `id` is a raw VM `Vec<T>` layout.
    fn vec_elem_layout(&self, _id: LayoutId) -> Option<LayoutId> {
        None
    }

    /// Returns the inner target `LayoutId` when `id` is a `VmRef` layout.
    fn ref_inner_layout(&self, _id: LayoutId) -> Option<LayoutId> {
        None
    }

    /// Writes a borrowed `&str` directly into an uninitialized `StrRef` VM slot without allocation.
    ///
    /// # Safety
    /// `dst` must point to aligned uninitialized storage for `id`, and `text` must outlive the
    /// synchronous VM invocation that reads this slot.
    unsafe fn write_str_ref_slot(
        &self,
        _text: &str,
        _dst: *mut u8,
        _id: LayoutId,
    ) -> Result<(), RawNativeError> {
        Err(RawNativeError::from(
            "str reference slot bridge is unavailable",
        ))
    }

    /// Reads the UTF-8 contents of an initialized `StrRef` VM slot without consuming its lease.
    ///
    /// # Safety
    /// `src` must point to an initialized aligned `StrRef` value of layout `id`.
    unsafe fn read_str_ref_slot(
        &self,
        _src: *const u8,
        _id: LayoutId,
    ) -> Result<String, RawNativeError> {
        Err(RawNativeError::from(
            "str reference slot bridge is unavailable",
        ))
    }

    /// Drops an initialized value at `ptr` described by `id`.
    ///
    /// # Safety
    /// `ptr` must point to a fully initialized aligned value of `id` and must not be dropped again.
    unsafe fn drop_slot_in_place(&self, _ptr: *mut u8, _id: LayoutId) {}

    /// Moves a raw slot value out as a type-erased dynamic runtime value (`rils_execution::Value`).
    ///
    /// # Safety
    /// `src` must point to a fully initialized aligned value of `id`; ownership is consumed on `Ok`.
    unsafe fn take_opaque_value(
        &mut self,
        _src: *mut u8,
        _id: LayoutId,
    ) -> Result<Box<dyn Any>, RawNativeError> {
        Err(RawNativeError::from("opaque value bridge is unavailable"))
    }

    /// Writes a type-erased dynamic runtime value (`rils_execution::Value`) into uninitialized `dst`.
    ///
    /// # Safety
    /// `dst` must point to properly aligned uninitialized storage for `id`.
    unsafe fn write_opaque_value(
        &mut self,
        _value: Box<dyn Any>,
        _dst: *mut u8,
        _id: LayoutId,
    ) -> Result<(), RawNativeError> {
        Err(RawNativeError::from("opaque value bridge is unavailable"))
    }

    /// Initializes a raw VM `Vec<T>` slot at `dst` of length `len` by invoking `write_elem`
    /// for each element index `0..len` with its aligned destination pointer.
    ///
    /// # Safety
    /// `dst` must point to uninitialized aligned storage for `vec_layout`.
    unsafe fn init_vec_slot(
        &mut self,
        _dst: *mut u8,
        _vec_layout: LayoutId,
        _len: usize,
        _write_elem: RawVecElemWriter<'_>,
    ) -> Result<(), RawNativeError> {
        Err(RawNativeError::from("raw Vec slot bridge is unavailable"))
    }

    /// Consumes a raw VM `Vec<T>` slot at `src`, invoking `read_elem` with each element's
    /// initialized aligned pointer in index order.
    ///
    /// # Safety
    /// `src` must point to an initialized raw VM `Vec<T>` of `vec_layout`; ownership is consumed.
    unsafe fn take_vec_slot(
        &mut self,
        _src: *mut u8,
        _vec_layout: LayoutId,
        _read_elem: RawVecElemReader<'_>,
    ) -> Result<(), RawNativeError> {
        Err(RawNativeError::from("raw Vec slot bridge is unavailable"))
    }

    /// Reads elements of a raw VM `Vec<T>` slot at `src` by shared reference without consuming
    /// ownership, invoking `read_elem` with each element's initialized aligned pointer in order.
    ///
    /// # Safety
    /// `src` must point to an initialized raw VM `Vec<T>` of `vec_layout`.
    unsafe fn read_vec_ref_slot(
        &mut self,
        _src: *const u8,
        _vec_layout: LayoutId,
        _read_elem: RawVecElemRefReader<'_>,
    ) -> Result<(), RawNativeError> {
        Err(RawNativeError::from(
            "raw Vec ref slot bridge is unavailable",
        ))
    }
}

/// Function pointer signature for static zero-boxing native stubs and raw host functions.
pub type RawNativeFn = unsafe fn(
    ctx: &mut dyn RawVmContext,
    args: &[RawSlot],
    ret: *mut u8,
) -> Result<(), RawNativeError>;
