//! Construct declared native enum payloads from their layout and variant metadata.
use super::{NativeRecordCodec, Type, TypedStorageContext, Value};
use rils_value::DynamicValue;
use std::rc::Rc;

impl TypedStorageContext<'_> {
    pub(super) fn construct_declared_variant(
        &self,
        ty: &Type,
        variant: &str,
        fields: Vec<Value>,
        unit: bool,
    ) -> Result<Value, String> {
        if !ty.is_concrete_type() {
            return Err(format!("cannot infer the complete enum type: {ty}"));
        }
        let (owner, _) = rils_frontend::standard_library::builtin_type_arguments(ty)
            .ok_or("missing enum declaration")?;
        let definition = rils_frontend::standard_library::builtin_enum_declarations()
            .iter()
            .find(|definition| definition.name == owner.path)
            .ok_or("missing enum declaration")?;
        let index = definition
            .variants
            .iter()
            .position(|entry| super::super::enum_variant_name(entry) == variant)
            .ok_or_else(|| format!("enum `{ty}` has no variant `{variant}`"))?;
        let expected = match &definition.variants[index] {
            crate::ast::EnumVariant::Unit { .. } if unit => 0,
            crate::ast::EnumVariant::Tuple { fields, .. } if !unit => fields.len(),
            _ => return Err(format!("incorrect constructor syntax for {ty}::{variant}")),
        };
        if fields.len() != expected {
            return Err(format!(
                "{ty}::{variant} expects {expected} fields, found {}",
                fields.len()
            ));
        }
        let layout = self.layout(ty)?;
        if layout
            .variant_name(index)
            .is_some_and(|name| name != variant)
        {
            return Err(format!("enum `{ty}` layout differs from its declaration"));
        }
        let child = layout
            .variant_payload_layout(index)
            .ok_or("missing variant payload layout")?;
        let mut codec =
            NativeRecordCodec::with_definitions(self.structs, self.enums).with_owned_conversion();
        let payload = if unit {
            DynamicValue::from_rust(child, ())?
        } else {
            // Generated native enum declarations use one payload field.
            let [value]: [Value; 1] = fields
                .try_into()
                .map_err(|_| "native enum requires one payload field")?;
            codec.into_native(value, child)?
        };
        super::super::native_instance::from_native(
            DynamicValue::variant(layout, index, payload)?,
            Rc::new(codec),
        )
    }
}
