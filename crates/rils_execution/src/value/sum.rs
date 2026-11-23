//! Inspect and transfer sum payloads while retaining their native layout.

use std::rc::Rc;

use rils_value::{DynamicPathStep, DynamicValueRef};

use crate::Type;

use super::{
    DynamicObject, EnumType, StructType, Value,
    borrowed_sum::{self, Branch},
    native_instance::NativeInstancePlace,
    record_codec::NativeRecordCodec,
};

/// Translate a resolved native enum declaration to its physical sum branch.
/// Source spellings and aliases must be resolved before entering this boundary.
pub fn declared_branch(owner: &str, variant: &str) -> Option<Branch> {
    type Variants =
        std::collections::HashMap<&'static str, std::collections::HashMap<&'static str, Branch>>;
    static VARIANTS: std::sync::OnceLock<Variants> = std::sync::OnceLock::new();
    VARIANTS
        .get_or_init(|| {
            rils_frontend::standard_library::builtin_enum_declarations()
                .iter()
                .filter_map(|definition| {
                    let declaration = rils_builtins::builtin(definition.name)?;
                    let arguments = vec![Type::Unknown; declaration.type_parameters.len()];
                    let ty = Type::from_builtin_name(declaration.path, &arguments)?;
                    let branches = definition
                        .variants
                        .iter()
                        .enumerate()
                        .filter_map(|(index, variant)| {
                            let branch = match (&ty, index) {
                                (Type::Option(_), 0) => Branch::None,
                                (Type::Option(_), 1) => Branch::Some,
                                (Type::Result(_, _), 0) => Branch::Ok,
                                (Type::Result(_, _), 1) => Branch::Err,
                                _ => return None,
                            };
                            Some((super::enum_variant_name(variant), branch))
                        })
                        .collect();
                    Some((declaration.path, branches))
                })
                .collect()
        })
        .get(owner)?
        .get(variant)
        .copied()
}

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
        super::borrowed::Read::View(view) => branch_view(view),
        _ => Ok(None),
    })?
}

fn branch_view(view: DynamicValueRef<'_>) -> Result<Option<Branch>, String> {
    Ok(match view.layout()?.rils_type() {
        Type::Option(_) => Some(if view.option_is_some()? {
            Branch::Some
        } else {
            Branch::None
        }),
        Type::Result(_, _) => Some(match view.variant_index()? {
            0 => Branch::Ok,
            1 => Branch::Err,
            _ => return Err("Result has an invalid variant tag".into()),
        }),
        _ => None,
    })
}

fn step(branch: Branch) -> Result<DynamicPathStep, String> {
    match branch {
        Branch::Some => Ok(DynamicPathStep::Some),
        Branch::Ok => Ok(DynamicPathStep::Variant(0)),
        Branch::Err => Ok(DynamicPathStep::Variant(1)),
        Branch::None => Err("None has no payload".into()),
    }
}

fn owner(object: &DynamicObject) -> Result<NativeInstancePlace, String> {
    NativeInstancePlace::with_codec(
        object.clone().into_shared(),
        Rc::new(codec(object, &[], &[])?),
    )
}

/// Project the active payload for a pattern probe without cloning its bytes.
pub fn borrow_payload(value: &Value, expected: Branch) -> Result<Value, String> {
    if branch(value)? != Some(expected) {
        return Err("sum payload does not match its branch".into());
    }
    match value {
        __reference_value if __reference_value.as_reference().is_some() => {
            borrowed_sum::payload(value, expected)
        }
        Value::Dynamic(object) => Ok(Value::from_reference(Rc::new(
            owner(object)?
                .project(step(expected)?)?
                .borrow(false, None)?,
        ))),

        _ => Err("sum payload has no native storage".into()),
    }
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
                object.with(|value| value.view_path(&[step(expected)?])?.copy_owned())??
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
