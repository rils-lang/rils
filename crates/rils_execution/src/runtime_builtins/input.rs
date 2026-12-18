//! Generic call-boundary readers. Concrete decoding belongs to declarations.
use crate::{RilsHostType, Value};
use rils_stdlib::native::bridge::NativeInput;

pub(crate) fn owned<T: NativeInput>(value: Value) -> Result<T, String> {
    if value.as_reference().is_some() {
        return Err("owned native input cannot consume a reference".into());
    }
    if value.is_partially_moved() {
        return Err("cannot consume a partially moved native input".into());
    }
    match value {
        Value::Native(object) => T::decode(object.into_dynamic().map_err(|e| e.1)?),
        Value::Dynamic(object) => {
            let native = match object.into_value() {
                Ok(value) => value,
                Err(failure) if failure.0.descriptor().layout().is_copy() => {
                    failure.0.with(|value| value.copy_owned())??
                }
                Err(failure) => return Err(failure.1),
            };
            T::decode(native)
        }
        Value::HostObject(_) => Err("host object has no declared native input conversion".into()),
    }
}

pub(crate) fn copy<T: RilsHostType + Copy>(value: &Value) -> Result<T, String> {
    use crate::value::borrowed::{Read, with_referent};
    with_referent(value, |value| match value {
        Read::Leaf(leaf) => T::with_leaf_ref(&leaf, |value| *value),
        Read::View(view) => T::with_composed_ref(view, |value| *value),
        Read::Str(_) => Err("str slice is not a Copy host value".into()),
        Read::Host(_) => Err("host object has no declared native borrow view".into()),
    })?
}

pub(crate) fn str_text(value: &Value) -> Result<String, String> {
    use crate::value::borrowed::{Read, with_referent};
    with_referent(value, |value| match value {
        Read::Str(text) => Ok(text.to_owned()),
        Read::Leaf(leaf) => leaf
            .with_rust::<rils_stdlib::stdlib::string::String, _>(|s| s.as_str().to_owned())
            .or_else(|_| leaf.with_rust::<String, _>(Clone::clone))
            .or_else(|_| {
                leaf.with_rust::<rils_stdlib::stdlib::path::PathBuf, _>(|p| {
                    p.as_str_raw().to_owned()
                })
            }),
        Read::View(view) => view
            .with_rust::<rils_stdlib::stdlib::string::String, _>(|s| s.as_str().to_owned())
            .or_else(|_| view.with_rust::<String, _>(Clone::clone))
            .or_else(|_| {
                view.with_rust::<rils_stdlib::stdlib::path::PathBuf, _>(|p| {
                    p.as_str_raw().to_owned()
                })
            }),
        Read::Host(_) => Err("expected `&str` or `string` argument".into()),
    })?
}

#[cfg(test)]
#[path = "../../tests/unit/native_input.rs"]
mod tests;
