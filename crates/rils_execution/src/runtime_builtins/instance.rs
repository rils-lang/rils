//! Borrowed access and result conversion for declaration-selected Rust instances.
use rils_native::NativeInstance;
use rils_value::DynamicValue;

use crate::{
    Type, Value,
    value::{native_receiver::NativeReceiver, record_codec::NativeRecordCodec},
};

pub(super) fn value<T: NativeInstance>(value: T) -> Result<Value, String> {
    NativeRecordCodec::default().from_native(DynamicValue::from_rust(T::native_layout(), value)?)
}

pub(super) fn shared<T: NativeInstance, R>(
    value: &Value,
    read: impl FnOnce(&T) -> R,
) -> Result<R, String> {
    let receiver =
        NativeReceiver::from_value(value)?.ok_or("expected a declared native instance")?;
    if receiver.descriptor().layout().rils_type() != &T::native_type() {
        return Err(format!("expected native instance {}", T::native_type()));
    }
    receiver.with(|view| view.with_rust(read))?
}

pub(super) fn mutable<T: NativeInstance, R>(
    value: &Value,
    write: impl FnOnce(&mut T) -> R,
) -> Result<R, String> {
    if !value
        .as_reference()
        .is_some_and(|reference| reference.mutable)
    {
        return Err("native mutation requires `&mut self`".into());
    }
    let receiver =
        NativeReceiver::from_value(value)?.ok_or("expected a declared native instance")?;
    if receiver.descriptor().layout().rils_type() != &T::native_type() {
        return Err(format!("expected native instance {}", T::native_type()));
    }
    receiver.with_mut(|mut view| view.with_rust_mut(write))?
}

pub(super) fn receiver_type(value: &Value) -> Option<Type> {
    NativeReceiver::from_value(value)
        .ok()
        .flatten()
        .map(|receiver| receiver.descriptor().layout().rils_type().clone())
}
