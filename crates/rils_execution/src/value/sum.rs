//! Inspect and transfer sum payloads while retaining their native layout.

use std::rc::Rc;

use super::{
    DynamicObject, EnumType, StructType, Value,
    borrowed_sum::{self, Branch},
    native_instance::NativeInstancePlace,
    record_codec::NativeRecordCodec,
};

pub(crate) fn codec(
    object: &DynamicObject,
    structs: &[Rc<StructType>],
    enums: &[Rc<EnumType>],
) -> Result<NativeRecordCodec, String> {
    let mut codec = NativeRecordCodec::with_definitions(structs, enums);
    if let Some(source) = object.descriptor().metadata::<NativeRecordCodec>() {
        object.with(|value| codec.retain_view_declarations(&source, value.view()))??;
    }
    Ok(codec)
}

/// Read only the discriminant; no child is copied or cloned.
pub fn branch(value: &Value) -> Result<Option<Branch>, String> {
    super::borrowed::with_referent(value, |value| match value {
        super::borrowed::Read::View(view) => Branch::read(view),
        _ => Ok(None),
    })?
}

fn owner(object: &DynamicObject) -> Result<NativeInstancePlace, String> {
    NativeInstancePlace::with_codec(
        object.clone().into_shared(),
        Rc::new(codec(object, &[], &[])?),
    )
}

/// Return a shared payload borrow that can outlive the current operation.
pub fn borrow_payload(value: &Value, expected: Branch) -> Result<Value, String> {
    if value.as_reference().is_some() {
        return borrowed_sum::payload(value, expected);
    }
    if branch(value)? != Some(expected) {
        return Err("sum payload does not match its branch".into());
    }
    probe_payload(value, expected)
}

/// The arm has checked this tag. A transient probe retains its source and uses
/// a checked projection. Only a binding needs its own lexical lease.
pub(crate) fn probe_payload(value: &Value, expected: Branch) -> Result<Value, String> {
    let reference = if let Some(parent) = value.as_reference() {
        borrowed_sum::project(&parent, expected)?
    } else if let Value::Dynamic(object) = value {
        owner(object)?
            .project(expected.payload_step()?)?
            .borrow(false, None)?
    } else {
        return Err("sum payload has no native storage".into());
    };
    Ok(Value::from_reference(Rc::new(reference)))
}

/// Move a bound payload from an owned sum. Borrowed sums retain their source.
pub fn bind_payload(value: &Value, expected: Branch) -> Result<Value, String> {
    if value.as_reference().is_some() {
        return borrow_payload(value, expected);
    }
    if branch(value)? != Some(expected) {
        return Err("sum payload does not match its branch".into());
    }
    match value {
        Value::Dynamic(object) => {
            let codec = codec(object, &[], &[])?;
            let payload = if object.descriptor().layout().is_copy() {
                object
                    .with(|value| value.view_path(&[expected.payload_step()?])?.copy_owned())??
            } else {
                object
                    .with_mut(|value| value.take_active_payload())??
                    .ok_or("None has no payload")?
                    .1
            };
            codec.from_native(payload)
        }
        _ => borrow_payload(value, expected),
    }
}

/// `?` consumes only Ok. Err keeps the original storage until the caller's
/// return declaration supplies the destination's complete generic arguments.
pub fn try_result(
    value: Value,
    structs: &[Rc<StructType>],
    enums: &[Rc<EnumType>],
) -> Result<Result<Value, Value>, String> {
    match branch(&value)? {
        Some(Branch::Err) => return Ok(Err(value)),
        Some(Branch::Ok) => {}
        _ => {
            return Err(format!(
                "the `?` operator requires Result, found {}",
                value.type_name()
            ));
        }
    }
    super::dynamic_result::take_owned_with_definitions(value, structs, enums)
}
