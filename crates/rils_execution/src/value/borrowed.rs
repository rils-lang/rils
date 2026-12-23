//! Borrow readers retain original storage guards across recursive inspections.

use std::{collections::HashSet, rc::Rc};

use rils_value::{DynamicValueRef, NativeLeafRef};

use super::{ReferenceValue, Value};

pub(crate) fn native_codec(
    value: &Value,
) -> Result<Option<std::rc::Rc<super::record_codec::NativeRecordCodec>>, String> {
    match value {
        __reference_value if __reference_value.as_reference().is_some() => {
            let reference = __reference_value
                .as_reference()
                .expect("checked reference handle");
            reference.native_codec()
        }
        Value::Dynamic(object) => Ok(Some(object.descriptor().metadata_or_insert_with(|| {
            std::rc::Rc::new(super::record_codec::NativeRecordCodec::default())
        }))),

        _ => Ok(None),
    }
}

#[derive(Clone)]
pub enum Read<'a> {
    View(DynamicValueRef<'a>),
    Leaf(NativeLeafRef<'a>),
    Str(&'a str),
    Host(&'a std::rc::Rc<super::HostObject>),
}

pub(crate) fn with_read<R>(
    value: &Value,
    dereference: bool,
    callback: impl for<'a> FnOnce(Read<'a>) -> R,
) -> Result<R, String> {
    if dereference && let Some(reference) = value.as_reference() {
        return reference.with_borrowed_target(callback);
    }
    with_raw_read(value, callback)
}

/// Follow receiver references while retaining every original storage guard.
/// Element comparisons use `with_read` instead to preserve reference identity.
pub(crate) fn with_referent<R>(
    value: &Value,
    callback: impl for<'a> FnOnce(Read<'a>) -> R,
) -> Result<R, String> {
    with_raw_read(value, |read| {
        read.with_referent(|target, _| callback(target))
    })?
}

pub fn with_raw_read<R>(
    value: &Value,
    callback: impl for<'a> FnOnce(Read<'a>) -> R,
) -> Result<R, String> {
    match value {
        Value::Dynamic(object) => object.with(|value| callback(Read::View(value.view()))),
        Value::Native(object) => object.with_leaf(|leaf| callback(Read::Leaf(leaf))),
        Value::HostObject(object) => Ok(callback(Read::Host(object))),
    }
}

impl Read<'_> {
    /// The last reference identifies the supplying storage when a field itself
    /// contains a reference into a different aggregate or module.
    pub fn with_referent<R>(
        self,
        callback: impl FnOnce(Read<'_>, Option<&ReferenceValue>) -> R,
    ) -> Result<R, String> {
        dereference_read(self, None, &mut HashSet::new(), callback)
    }
}

fn dereference_read<R>(
    value: Read<'_>,
    source: Option<&ReferenceValue>,
    visited: &mut HashSet<*const ReferenceValue>,
    callback: impl FnOnce(Read<'_>, Option<&ReferenceValue>) -> R,
) -> Result<R, String> {
    let reference = match &value {
        Read::View(view) if view.layout()?.is_rust_type::<Rc<ReferenceValue>>() => {
            view.with_rust::<Rc<ReferenceValue>, _>(Rc::clone)?
        }
        Read::Leaf(leaf) if leaf.is_rust_type::<Rc<ReferenceValue>>() => {
            leaf.with_rust::<Rc<ReferenceValue>, _>(Rc::clone)?
        }
        _ => return Ok(callback(value, source)),
    };
    if visited.len() >= 256 || !visited.insert(Rc::as_ptr(&reference)) {
        return Err("cyclic or excessively deep reference projection".to_owned());
    }
    reference.with_borrowed_target(|target| {
        dereference_read(target, Some(&reference), visited, callback)
    })?
}
