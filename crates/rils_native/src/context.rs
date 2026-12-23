//! Execution services for declaration-owned methods that call back into Rils.
use std::rc::Rc;

use rils_syntax::Type;
use rils_value::{
    DynamicLayout, DynamicPathStep, DynamicValue, DynamicValueMut, DynamicValueRef, NativeLeafRef,
};

/// A scoped read. No pointer or borrow can escape the callback that supplies it.
pub enum NativeRead<'a> {
    View(DynamicValueRef<'a>),
    Leaf(NativeLeafRef<'a>),
    Str(&'a str),
    Host(Type),
}

impl NativeRead<'_> {
    pub fn with_rust<T: 'static, R>(&self, callback: impl FnOnce(&T) -> R) -> Result<R, String> {
        match self {
            Self::View(view) => view.with_rust(callback),
            Self::Leaf(leaf) => leaf.with_rust(callback),
            Self::Str(_) | Self::Host(_) => Err("expected native storage".into()),
        }
    }

    /// Borrow UTF-8 text from a `&str` slice without allocating.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }
}

/// Values and callback errors remain owned by the execution backend. The
/// standard library chooses operations; the backend only grants checked access.
pub trait NativeCallContext {
    type Value;
    type Error: From<String>;

    /// Type information without extracting or cloning the language payload.
    fn type_name(&self, value: &Self::Value) -> String;
    /// Returns whether `value` is a borrowed slice (`&[T]` or `&mut [T]`).
    fn is_slice(&self, _value: &Self::Value) -> bool {
        false
    }
    /// Returns the active `(start, end)` window if `value` is a sub-sliced `&[T]`/`&mut [T]`.
    fn slice_window(&self, _value: &Self::Value) -> Result<Option<(usize, usize)>, Self::Error> {
        Ok(None)
    }
    /// Creates a zero-copy `&[T]` or `&mut [T]` sub-slice borrowing from `receiver`.
    fn subslice(
        &self,
        receiver: &Self::Value,
        start: usize,
        end: usize,
        mutable: bool,
    ) -> Result<Self::Value, Self::Error> {
        let _ = (receiver, start, end, mutable);
        Err("slice subslicing is unavailable in this native context"
            .to_owned()
            .into())
    }
    /// Render with the caller's script and host formatting implementations.
    fn format_value(
        &mut self,
        value: &Self::Value,
        spec: &rils_syntax::format::FormatSpec,
    ) -> Result<String, Self::Error>;
    /// Write to the embedding application's output channel.
    fn write_output(&self, text: &str, newline: bool) -> Result<(), Self::Error>;
    /// Write to the embedding application's error output channel.
    fn write_error_output(&self, text: &str, newline: bool) -> Result<(), Self::Error>;

    fn read<R>(
        &self,
        value: &Self::Value,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error>;
    /// Read exactly the referent of a value, preserving any reference stored there.
    fn read_once<R>(
        &self,
        value: &Self::Value,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error>;
    /// Borrow two values for one native operation without exposing their storage.
    fn read_pair<R>(
        &self,
        left: &Self::Value,
        right: &Self::Value,
        callback: impl FnOnce(NativeRead<'_>, NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error>;
    fn with_mut<T: 'static, R>(
        &self,
        value: &Self::Value,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Result<R, Self::Error>;
    /// Commit a short storage operation after all script callbacks have returned.
    fn with_storage_mut<R>(
        &self,
        value: &Self::Value,
        callback: impl FnOnce(DynamicValueMut<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error>;
    /// Move one input into storage. The writer returns success once it has
    /// installed the value; its declarations then belong to the receiver.
    fn install_storage_value<R>(
        &self,
        receiver: &Self::Value,
        input: DynamicValue,
        install: impl FnOnce(DynamicValueMut<'_>, DynamicValue) -> Result<R, String>,
    ) -> Result<R, Self::Error> {
        self.with_storage_mut(receiver, |storage| install(storage, input))
    }
    /// Move a language value into a validated layout while retaining its declarations.
    fn encode_owned(
        &mut self,
        value: Self::Value,
        layout: Rc<DynamicLayout>,
    ) -> Result<DynamicValue, Self::Error>;
    /// Explicitly clone a borrowed value using its registered native operations.
    fn clone_referent(&self, value: &Self::Value) -> Result<Self::Value, Self::Error>;
    /// Read a projected view, following execution-owned lexical references.
    fn read_view<R>(
        &self,
        view: DynamicValueRef<'_>,
        callback: impl FnOnce(NativeRead<'_>) -> Result<R, String>,
    ) -> Result<R, Self::Error>;
    /// Dispatch a registered native method without materializing or cloning a view.
    fn invoke_native_view(
        &self,
        receiver: DynamicValueRef<'_>,
        method: &str,
        arguments: &[Self::Value],
    ) -> Result<Option<Self::Value>, Self::Error>;
    fn project(
        &self,
        value: &Self::Value,
        step: DynamicPathStep,
    ) -> Result<Self::Value, Self::Error>;
    /// Project a mutable checked layout step from a mutable reference value.
    fn project_mut(
        &self,
        value: &Self::Value,
        step: DynamicPathStep,
    ) -> Result<Self::Value, Self::Error> {
        let _ = (value, step);
        Err("mutable projection is unavailable in this native context"
            .to_owned()
            .into())
    }
    fn reference(&self, value: Self::Value, mutable: bool) -> Result<Self::Value, Self::Error>;
    /// Reborrow an existing value without moving or cloning its language payload.
    fn shared_reference(&self, value: &Self::Value) -> Result<Self::Value, Self::Error>;
    /// Borrow the immediate value, without following references stored inside it.
    fn shared_reference_once(&self, value: &Self::Value) -> Result<Self::Value, Self::Error>;
    /// Reborrow a mutable reference without consuming its language value.
    fn mutable_reference(&self, value: &Self::Value) -> Result<Self::Value, Self::Error>;
    fn publish(&self, value: DynamicValue) -> Result<Self::Value, Self::Error>;
    fn layout(&self, ty: &Type) -> Result<Rc<DynamicLayout>, Self::Error>;
    fn invoke_trait(
        &mut self,
        receiver: &Self::Value,
        trait_type: &Type,
        method: &str,
        arguments: Vec<Self::Value>,
    ) -> Result<Option<Self::Value>, Self::Error>;
    /// Invoke a Rils function or closure value with the supplied arguments.
    fn call_callable(
        &mut self,
        callee: &Self::Value,
        arguments: Vec<Self::Value>,
    ) -> Result<Self::Value, Self::Error> {
        let _ = (callee, arguments);
        Err("callable invocation is unavailable in this native context"
            .to_owned()
            .into())
    }
    fn invoke_native(
        &self,
        receiver: &Self::Value,
        method: &str,
        arguments: &[Self::Value],
    ) -> Result<Option<Self::Value>, Self::Error>;
    /// Publish owned native elements with their concrete item layout and declarations.
    fn publish_owned_iterator(
        &self,
        iterator_type: Type,
        item_layout: Rc<DynamicLayout>,
        items: Vec<DynamicValue>,
    ) -> Result<Self::Value, Self::Error>;
    /// Create a zero-copy `&str` sub-slice borrowing from `receiver` (`&str` or `string`),
    /// preserving static or local provenance.
    fn slice_str(
        &self,
        receiver: &Self::Value,
        start: usize,
        end: usize,
    ) -> Result<Self::Value, Self::Error>;
    /// Create a read-only `&[u8]` byte slice borrowing from `receiver` (`&str` or `string`),
    /// preserving static or local provenance and active borrow leases.
    fn slice_bytes(&self, receiver: &Self::Value) -> Result<Self::Value, Self::Error>;
}
