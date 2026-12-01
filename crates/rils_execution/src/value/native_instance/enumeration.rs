//! Enum metadata and variant fields retain paths into the original native owner.

use std::rc::Rc;

use rils_value::{DynamicLayout, DynamicPathStep};

use super::{NativeInstancePlace, Value, value_definition};
use crate::{Type, ast::EnumVariant, value::EnumType};

pub struct NativeEnumVariant {
    pub definition: Rc<EnumType>,
    pub index: usize,
}

impl NativeEnumVariant {
    pub(crate) fn new(definition: Rc<EnumType>, index: usize) -> Result<Self, String> {
        if index >= definition.variants.len() {
            return Err(format!(
                "enum `{}` has no variant at index {index}",
                definition.name
            ));
        }
        Ok(Self { definition, index })
    }

    pub fn declaration(&self) -> &EnumVariant {
        &self.definition.variants[self.index]
    }

    pub fn name(&self) -> &str {
        crate::value::enum_variant_name(self.declaration())
    }

    pub fn field_names(&self) -> Vec<String> {
        match self.declaration() {
            EnumVariant::Unit { .. } => vec![],
            EnumVariant::Tuple { fields, .. } => {
                (0..fields.len()).map(|index| index.to_string()).collect()
            }
            EnumVariant::Record { fields, .. } => {
                fields.iter().map(|field| field.name.clone()).collect()
            }
        }
    }
}

pub(crate) fn validate_layout(layout: &DynamicLayout, definition: &EnumType) -> Result<(), String> {
    let Type::Named { arguments, .. } = layout.rils_type() else {
        return Err("enum requires a nominal layout".into());
    };
    if arguments.len() != definition.generic_parameters.len() {
        return Err(format!(
            "enum `{}` has wrong type argument count",
            definition.name
        ));
    }
    let alternatives = layout
        .variant_alternatives()
        .ok_or("enum has no variant layout")?;
    if alternatives.len() != definition.variants.len() {
        return Err(format!(
            "enum `{}` has wrong variant count",
            definition.name
        ));
    }
    for (index, (declaration, payload)) in definition.variants.iter().zip(alternatives).enumerate()
    {
        let name = crate::value::enum_variant_name(declaration);
        if layout.variant_name(index) != Some(name) {
            return Err(format!(
                "enum `{}` variant order differs from its declaration",
                definition.name
            ));
        }
        let expected = match declaration {
            EnumVariant::Unit { .. } => {
                if payload.rils_type() != &Type::Unit {
                    return Err(format!("unit variant `{name}` has a payload layout"));
                }
                continue;
            }
            EnumVariant::Tuple { fields, .. } => (0..fields.len())
                .map(|index| index.to_string())
                .collect::<Vec<_>>(),
            EnumVariant::Record { fields, .. } => {
                fields.iter().map(|field| field.name.clone()).collect()
            }
        };
        let fields = payload
            .record_fields()
            .ok_or_else(|| format!("variant `{name}` has no aggregate layout"))?;
        if fields.len() != expected.len()
            || fields
                .iter()
                .zip(expected)
                .any(|(field, name)| field.name() != name)
        {
            return Err(format!("variant `{name}` has wrong field order"));
        }
    }
    Ok(())
}

pub fn enum_variant(value: &Value) -> Result<Option<NativeEnumVariant>, String> {
    if !matches!(value, Value::Dynamic(_)) {
        return Ok(None);
    }
    let Some(crate::value::Declaration::EnumType(definition)) = value_definition(value)? else {
        return Ok(None);
    };
    let index = match value {
        __reference_value if __reference_value.as_reference().is_some() => {
            let reference = __reference_value
                .as_reference()
                .expect("checked reference handle");
            reference.with_native_view(|view| view.variant_index())??
        }
        Value::Dynamic(object) => object.with(|payload| payload.variant_index())??,

        _ => unreachable!(),
    };
    NativeEnumVariant::new(definition, index).map(Some)
}

pub fn borrow_variant_field(value: &Value, index: usize, name: &str) -> Result<Value, String> {
    project_variant_field(value, index, name, false)
}

/// Bind a variant field with the permissions of its borrowed source.
pub fn bind_variant_field(value: &Value, index: usize, name: &str) -> Result<Value, String> {
    project_variant_field(value, index, name, true)
}

fn project_variant_field(
    value: &Value,
    index: usize,
    name: &str,
    preserve_mutability: bool,
) -> Result<Value, String> {
    let reference = match value {
        __reference_value if __reference_value.as_reference().is_some() => {
            let reference = __reference_value
                .as_reference()
                .expect("checked reference handle");
            {
                let payload = Rc::new(
                    reference
                        .project_native_variant(index)?
                        .ok_or("enum reference has no native payload")?,
                );
                let child = payload
                    .project_native_field(name)?
                    .ok_or_else(|| format!("variant has no field `{name}`"))?;
                child.reborrow(preserve_mutability && child.mutable)?
            }
        }
        Value::Dynamic(object) => NativeInstancePlace::new(object.clone())?
            .project(DynamicPathStep::Variant(index))?
            .field(name)?
            .borrow(false, None)?,

        _ => return Err("value is not a native enum".into()),
    };
    Ok(Value::from_reference(Rc::new(reference)))
}
