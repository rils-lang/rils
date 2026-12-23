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
    let Value::Dynamic(object) = value else {
        return Err("sum payload has no native storage".into());
    };
    let reference = owner(object)?
        .project(expected.payload_step()?)?
        .borrow(false, None)?;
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

/// `?` consumes only Ok/Some. Err/None keeps the original storage until the
/// caller's return declaration supplies the destination's complete generic arguments.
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

/// `?` consumes `Result::Ok` or `Option::Some`, returning `Ok(inner)`, and
/// returns `Err(carrier)` for `Result::Err` or `Option::None` so the enclosing
/// function can propagate it into its return type.
pub fn try_operand(
    value: Value,
    structs: &[Rc<StructType>],
    enums: &[Rc<EnumType>],
) -> Result<Result<Value, Value>, String> {
    match branch(&value)? {
        Some(Branch::Err | Branch::None) => Ok(Err(value)),
        Some(Branch::Ok) => {
            super::dynamic_result::take_owned_with_definitions(value, structs, enums)
        }
        Some(Branch::Some) => {
            match super::dynamic_option::take_owned_with_definitions(value, structs, enums)? {
                Some(item) => Ok(Ok(item)),
                None => Err("Option::Some had no payload".into()),
            }
        }
        _ => Err(format!(
            "the `?` operator can only be applied to `Result` or `Option`, found {}",
            value.type_name()
        )),
    }
}
