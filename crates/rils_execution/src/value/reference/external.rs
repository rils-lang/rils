//! External reference bridge allowing linear-stack VM references (`VmRef`) to
//! cross the `Value` boundary without losing borrow-header guards or write-back.

use std::{any::Any, rc::Rc};

use crate::{Type, environment::AssignError};

use super::Value;

/// External target backing a [`super::ReferenceValue`] that lives outside `StorageSlot`
/// (for example, a 16-byte `VmRef` pointing into `VmStack`, `CaptureCell`, or `ModuleSlot`).
pub trait ExternalReference: Any {
    /// Materializes a read-only `Value` view of the referent for boundary inspection
    /// (`Display`, `Debug`, `PartialEq`, `Hash`, `NativeReceiver`, etc.).
    fn snapshot(&self) -> Result<Value, String>;

    /// Reads the referent under Rils `Copy` semantics (`*r`).
    fn read_copy(&self, mutable: bool) -> Result<Value, String>;

    /// Explicitly clones the referent (`Clone::clone`).
    fn clone_value(&self, mutable: bool) -> Result<Value, String>;

    /// Writes `value` directly into the underlying external storage (`*r = value`).
    fn write(&self, value: Value) -> Result<(), AssignError>;

    /// Creates a reborrowed handle with at most `mutable` permission.
    fn reborrow(&self, mutable: bool) -> Result<Rc<dyn ExternalReference>, String>;

    /// Returns the logical Rils type of the referent without copying its payload.
    fn referent_type(&self) -> Result<Type, String>;

    /// Lexical frame depth of the referent (`u16::MAX` for static/global storage).
    fn frame_depth(&self) -> u16;

    /// Downcast hook for lossless recovery by the owning VM.
    fn as_any(&self) -> &dyn Any;
}
