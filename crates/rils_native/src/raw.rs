//! Raw linear-slot ABI shared by the bytecode VM, standard library, and typed Rust host adapters.

use std::fmt;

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
}

/// Function pointer signature for static zero-boxing native stubs and raw host functions.
pub type RawNativeFn = unsafe fn(
    ctx: &mut dyn RawVmContext,
    args: &[RawSlot],
    ret: *mut u8,
) -> Result<(), RawNativeError>;
