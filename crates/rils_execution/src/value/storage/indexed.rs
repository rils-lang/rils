//! A concrete construction plan owns layouts, never pointers into an instance.
use super::*;
use crate::ast::EnumVariant;
use rils_value::{DynamicLayout, DynamicValue};

pub struct BoundConstructor {
    codec: NativeRecordCodec,
    layout: Rc<DynamicLayout>,
    variant: Option<usize>,
    payload: Rc<DynamicLayout>,
    fields: Payload,
}

enum Payload {
    Record(Vec<Rc<DynamicLayout>>),
    Unit,
    Direct,
}

impl TypedStorageContext<'_> {
    pub fn bind_constructor(
        &self,
        ty: &Type,
        variant: Option<usize>,
    ) -> Result<BoundConstructor, String> {
        if !ty.is_concrete_type() {
            return Err(format!("cannot infer the complete constructor type: {ty}"));
        }
        let layout = self.layout(ty)?;
        let codec =
            NativeRecordCodec::with_definitions(self.structs, self.enums).with_owned_conversion();
        let payload = match variant {
            Some(index) => layout
                .variant_payload_layout(index)
                .ok_or("invalid constructor variant")?,
            None => layout.clone(),
        };
        let fields = match variant {
            None => {
                let Some(super::super::Declaration::StructType(def)) = codec.nominal_definition(ty)
                else {
                    return Err(format!("no struct declaration for {ty}"));
                };
                if def.opaque_native {
                    return Err(format!("cannot construct opaque type {ty} from fields"));
                }
                let fields = payload.record_fields().ok_or("missing record layout")?;
                if !fields
                    .iter()
                    .map(|field| field.name())
                    .eq(def.fields.iter().map(|field| field.name.as_str()))
                {
                    return Err(format!("record layout does not match {ty}"));
                }
                Payload::Record(fields.iter().map(|field| field.layout_handle()).collect())
            }
            Some(index) => {
                let schema = self.enum_schema(ty)?;
                let entry = schema
                    .variants
                    .get(index)
                    .ok_or("invalid constructor variant")?;
                if let Some(def) = schema.nominal {
                    super::super::native_instance::validate_enum_layout(&layout, def)?;
                } else if layout
                    .variant_name(index)
                    .is_some_and(|name| name != super::super::enum_variant_name(entry))
                {
                    return Err(format!("native variant layout does not match {ty}"));
                }
                match entry {
                    EnumVariant::Unit { .. } => Payload::Unit,
                    EnumVariant::Tuple { fields, .. }
                        if schema.nominal.is_none() && fields.len() == 1 =>
                    {
                        Payload::Direct
                    }
                    _ if schema.nominal.is_none() => {
                        return Err(format!("unsupported native variant payload in {ty}"));
                    }
                    _ => Payload::Record(
                        payload
                            .record_fields()
                            .ok_or("missing variant record layout")?
                            .iter()
                            .map(|field| field.layout_handle())
                            .collect(),
                    ),
                }
            }
        };
        Ok(BoundConstructor {
            codec,
            layout,
            variant,
            payload,
            fields,
        })
    }
}

impl BoundConstructor {
    pub fn construct(&self, values: Vec<Value>) -> Result<Value, String> {
        // Each instance retains the native operations of its own moved children.
        let mut codec = self.codec.clone();
        let payload = match &self.fields {
            Payload::Unit if values.is_empty() => {
                DynamicValue::from_rust(self.payload.clone(), ())?
            }
            Payload::Direct => {
                let [value] = values
                    .try_into()
                    .map_err(|_| "native variant requires one field")?;
                codec.into_native(value, self.payload.clone())?
            }
            Payload::Record(fields) if values.len() == fields.len() => {
                let children = values
                    .into_iter()
                    .zip(fields)
                    .map(|(value, layout)| codec.into_native(value, layout.clone()))
                    .collect::<Result<_, _>>()?;
                DynamicValue::record(self.payload.clone(), children)?
            }
            _ => return Err("constructor field count differs from layout".into()),
        };
        let value = match self.variant {
            Some(index) => DynamicValue::variant(self.layout.clone(), index, payload)?,
            None => payload,
        };
        super::super::native_instance::from_native(value, Rc::new(codec))
    }
}
