//! Execute lowered pattern matching instructions (`ReadTag`, `ProjectField`).
//!
//! Preserves cross-image nominal declaration validation and borrowed/owned
//! projection semantics without carrying `HirPattern` into the VM.

use std::rc::Rc;

use rils_execution::value::{
    Declaration, Value,
    borrowed::{Read, with_raw_read},
    borrowed_sum,
    native_instance::{NativeEnumVariant, NativeInstancePlace},
    record_codec::NativeRecordCodec,
    sum,
};
use rils_frontend::standard_library::BuiltinEnumDeclaration;
use rils_value::DynamicPathStep;

use super::*;
use crate::ast::{EnumVariant, NamedField};

fn same_fields(left: &[NamedField], right: &[NamedField]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.name == b.name && a.type_annotation == b.type_annotation)
}

fn same_variant(expected: &EnumVariant, actual: &EnumVariant) -> bool {
    use EnumVariant::*;
    match (expected, actual) {
        (Unit { name: a, .. }, Unit { name: b, .. }) => a == b,
        (
            Tuple {
                name: a,
                fields: left,
                ..
            },
            Tuple {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && left == right,
        (
            Record {
                name: a,
                fields: left,
                ..
            },
            Record {
                name: b,
                fields: right,
                ..
            },
        ) => a == b && same_fields(left, right),
        _ => false,
    }
}

fn struct_owner_matches(
    expected: &Rc<StructType>,
    actual: &Rc<StructType>,
) -> Result<bool, String> {
    if Rc::ptr_eq(expected, actual) {
        return Ok(true);
    }
    if expected.name != actual.name {
        return Ok(false);
    }
    if !same_fields(&expected.fields, &actual.fields) {
        return Err(format!(
            "pattern does not match the declaration of {} in the supplying image",
            expected.name
        ));
    }
    Ok(true)
}

fn enum_owner_matches(expected: &Rc<EnumType>, actual: &NativeEnumVariant) -> Result<bool, String> {
    if Rc::ptr_eq(expected, &actual.definition) {
        return Ok(true);
    }
    if expected.name != actual.definition.name {
        return Ok(false);
    }
    let compatible = expected.host_definition == actual.definition.host_definition
        && expected
            .variants
            .get(actual.index)
            .is_some_and(|variant| same_variant(variant, actual.declaration()));
    if !compatible {
        return Err(format!(
            "pattern does not match the declaration of {} in the supplying image",
            expected.name
        ));
    }
    Ok(true)
}

impl VirtualMachine<'_> {
    pub(super) fn read_tag(
        &self,
        source: usize,
        type_id: usize,
        span: Span,
    ) -> Result<u32, BytecodeError> {
        let value = self.frame().registers[source]
            .as_ref()
            .ok_or_else(|| BytecodeError::new("read tag source register is empty", span))?;
        let Some(RuntimeType::Enum(decl)) = self.linked_types.get(type_id) else {
            return Err(BytecodeError::new(
                "read tag target is not an enum declaration",
                span,
            ));
        };
        if let Some(builtin) = BuiltinEnumDeclaration::named(&decl.name)
            && builtin.native_branch(0).is_some()
        {
            let branch = sum::branch(value).map_err(|message| BytecodeError::new(message, span))?;
            let tag = branch
                .and_then(|branch| {
                    (0..builtin.variants.len())
                        .find(|&index| builtin.native_branch(index) == Some(branch))
                })
                .map_or(u32::MAX, |index| index as u32);
            return Ok(tag);
        }
        let source_codec = match value {
            Value::Dynamic(object) => object.descriptor().metadata::<NativeRecordCodec>(),
            _ => None,
        };
        with_raw_read(value, |read| {
            read.with_referent(|read, reference| {
                let Read::View(view) = read else {
                    return Ok(u32::MAX);
                };
                let target_codec;
                let codec = if let Some(reference) = reference {
                    target_codec = reference.native_codec()?;
                    target_codec.as_deref()
                } else {
                    source_codec.as_deref()
                };
                let layout = view.layout()?;
                let declaration =
                    codec.and_then(|codec| codec.nominal_definition(layout.rils_type()));
                let Some(Declaration::EnumType(actual_decl)) = declaration else {
                    return Ok(u32::MAX);
                };
                let index = view.variant_index()?;
                let active = NativeEnumVariant::new(actual_decl, index)?;
                if !enum_owner_matches(decl, &active)? {
                    return Ok(u32::MAX);
                }
                u32::try_from(index).map_err(|_| "enum variant index exceeds u32".to_owned())
            })?
        })
        .map_err(|message| BytecodeError::new(message, span))?
        .map_err(|message| BytecodeError::new(message, span))
    }

    pub(super) fn project_field(
        &self,
        source: usize,
        type_id: usize,
        variant: Option<usize>,
        field: usize,
        access: MirFieldAccess,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let value = self.frame().registers[source]
            .as_ref()
            .ok_or_else(|| BytecodeError::new("field projection source register is empty", span))?;
        if let Some(variant_index) = variant
            && let Some(branch) =
                RuntimeType::native_pattern_branch(self.linked_types, type_id, variant_index)
        {
            if field != 0 {
                return Err(BytecodeError::new(
                    "sum variant payload projection index out of bounds",
                    span,
                ));
            }
            let result = match access {
                MirFieldAccess::Move => sum::bind_payload(value, branch),
                MirFieldAccess::BorrowShared => {
                    if value.as_reference().is_some() {
                        borrowed_sum::payload(value, branch)
                    } else {
                        sum::borrow_payload(value, branch)
                    }
                }
                MirFieldAccess::BorrowMut => borrowed_sum::bind_payload(value, branch),
            };
            return result.map_err(|message| BytecodeError::new(message, span));
        }

        self.verify_projected_owner(value, type_id, variant, span)?;

        let step = DynamicPathStep::Field(field);
        if let Some(reference) = value.as_reference() {
            let mutable = matches!(access, MirFieldAccess::BorrowMut);
            let child = match variant {
                Some(index) => reference
                    .project_native_steps(&[DynamicPathStep::Variant(index), step], mutable)
                    .map_err(|message| BytecodeError::new(message, span))?,
                None => reference
                    .project_native_steps(&[step], mutable)
                    .map_err(|message| BytecodeError::new(message, span))?,
            }
            .ok_or_else(|| BytecodeError::new("expected native field", span))?;
            return Ok(Value::from_reference(Rc::new(child)));
        }
        let Value::Dynamic(object) = value else {
            return Err(BytecodeError::new("expected native aggregate", span));
        };
        let mut place = NativeInstancePlace::new(object.clone())
            .map_err(|message| BytecodeError::new(message, span))?;
        if let Some(index) = variant {
            place = place
                .project(DynamicPathStep::Variant(index))
                .map_err(|message| BytecodeError::new(message, span))?;
        }
        let field_place = place
            .project(step)
            .map_err(|message| BytecodeError::new(message, span))?;
        match access {
            MirFieldAccess::Move => field_place
                .take()
                .map_err(|message| BytecodeError::new(message, span)),
            MirFieldAccess::BorrowShared => field_place
                .borrow(false, None)
                .map(|reference| Value::from_reference(Rc::new(reference)))
                .map_err(|message| BytecodeError::new(message, span)),
            MirFieldAccess::BorrowMut => field_place
                .borrow(true, None)
                .map(|reference| Value::from_reference(Rc::new(reference)))
                .map_err(|message| BytecodeError::new(message, span)),
        }
    }

    fn verify_projected_owner(
        &self,
        value: &Value,
        type_id: usize,
        variant: Option<usize>,
        span: Span,
    ) -> Result<(), BytecodeError> {
        let expected = self
            .linked_types
            .get(type_id)
            .ok_or_else(|| BytecodeError::new("invalid projected nominal type", span))?;
        let source_codec = match value {
            Value::Dynamic(object) => object.descriptor().metadata::<NativeRecordCodec>(),
            _ => None,
        };
        let matched = with_raw_read(value, |read| {
            read.with_referent(|read, reference| {
                let Read::View(view) = read else {
                    return Ok(false);
                };
                let target_codec;
                let codec = if let Some(reference) = reference {
                    target_codec = reference.native_codec()?;
                    target_codec.as_deref()
                } else {
                    source_codec.as_deref()
                };
                let layout = view.layout()?;
                let declaration =
                    codec.and_then(|codec| codec.nominal_definition(layout.rils_type()));
                match (expected, declaration, variant) {
                    (RuntimeType::Struct(decl), Some(Declaration::StructType(actual)), None)
                        if !decl.opaque_native =>
                    {
                        struct_owner_matches(decl, &actual)
                    }
                    (
                        RuntimeType::Enum(decl),
                        Some(Declaration::EnumType(actual)),
                        Some(expected_variant),
                    ) => {
                        let active = NativeEnumVariant::new(actual, view.variant_index()?)?;
                        Ok(enum_owner_matches(decl, &active)? && active.index == expected_variant)
                    }
                    _ => Ok(false),
                }
            })?
        })
        .map_err(|message| BytecodeError::new(message, span))?
        .map_err(|message| BytecodeError::new(message, span))?;
        if !matched {
            return Err(BytecodeError::new(
                "projected value does not match its nominal declaration",
                span,
            ));
        }
        Ok(())
    }
}
