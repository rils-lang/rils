//! Declaration fields mapped onto a checked enum storage layout.
use std::rc::Rc;

use rils_value::DynamicValueRef;

use super::{DynamicLayout, DynamicValue, Type};

#[derive(Clone)]
enum Payload {
    Unit,
    Direct,
    Fields,
}

#[derive(Clone)]
struct Variant {
    payload: Rc<DynamicLayout>,
    kind: Payload,
    fields: Vec<Rc<DynamicLayout>>,
}

#[derive(Clone)]
pub struct EnumShape {
    layout: Rc<DynamicLayout>,
    compact: bool,
    variants: Vec<Variant>,
}

impl EnumShape {
    /// Field types are substituted using the call's concrete generic bindings.
    /// A single field may occupy the payload directly; a record payload retains
    /// declaration field positions and names. Neither case depends on type names.
    pub fn bind(
        layout: Rc<DynamicLayout>,
        declaration: &[(&str, &[(&str, Type)])],
    ) -> Result<Self, String> {
        let mut variants = Vec::with_capacity(declaration.len());
        for (index, (name, fields)) in declaration.iter().enumerate() {
            if layout
                .variant_name(index)
                .is_some_and(|actual| actual != *name)
            {
                return Err("native enum variants differ from their declaration".into());
            }
            let payload = layout
                .variant_payload_layout(index)
                .ok_or("native enum has no declared variant payload")?;
            let (kind, mapped) = if fields.is_empty() {
                if payload.rils_type() != &Type::Unit || !payload.is_rust_type::<()>() {
                    return Err("unit enum variant requires unit payload storage".into());
                }
                (Payload::Unit, Vec::new())
            } else if fields.len() == 1 && payload.rils_type() == &fields[0].1 {
                (Payload::Direct, vec![payload.clone()])
            } else {
                let actual = payload
                    .record_fields()
                    .ok_or("native enum payload requires declared fields")?;
                if actual.len() != fields.len()
                    || actual.iter().zip(*fields).any(|(actual, (name, ty))| {
                        actual.name() != *name || actual.layout().rils_type() != ty
                    })
                {
                    return Err("native enum fields differ from their declaration".into());
                }
                (
                    Payload::Fields,
                    actual.iter().map(|field| field.layout_handle()).collect(),
                )
            };
            variants.push(Variant {
                payload,
                kind,
                fields: mapped,
            });
        }
        if declaration.is_empty() || layout.variant_payload_layout(declaration.len()).is_some() {
            return Err("native enum variant count differs from its declaration".into());
        }
        let compact = layout.option_item().is_some();
        Ok(Self {
            layout,
            compact,
            variants,
        })
    }

    pub fn field_layout(&self, variant: usize, field: usize) -> Result<Rc<DynamicLayout>, String> {
        self.variants
            .get(variant)
            .and_then(|variant| variant.fields.get(field))
            .cloned()
            .ok_or_else(|| "native enum field index is out of bounds".into())
    }

    pub fn active_fields<'a>(
        &self,
        value: DynamicValueRef<'a>,
    ) -> Result<(usize, Vec<DynamicValueRef<'a>>), String> {
        if !self.layout.compatible_with(value.layout()?.as_ref()) {
            return Err("native enum view has a different layout".into());
        }
        let index = if self.compact {
            usize::from(value.option_is_some()?)
        } else {
            value.variant_index()?
        };
        let variant = self
            .variants
            .get(index)
            .ok_or("native enum tag is out of bounds")?;
        if matches!(variant.kind, Payload::Unit) {
            return Ok((index, Vec::new()));
        }
        let payload = if self.compact {
            value.option_item()?
        } else {
            value.variant_payload()?
        };
        let fields = match variant.kind {
            Payload::Direct => vec![payload],
            Payload::Fields => (0..variant.fields.len())
                .map(|index| payload.field(index))
                .collect::<Result<Vec<_>, _>>()?,
            Payload::Unit => unreachable!(),
        };
        Ok((index, fields))
    }

    /// Move only after all active fields have passed the plan's preflight.
    pub fn take_checked(&self, mut value: DynamicValue) -> (usize, Vec<DynamicValue>) {
        let active = value.take_active_payload().expect("checked enum payload");
        let Some((index, mut payload)) = active else {
            assert!(self.compact, "only a compact empty payload lacks storage");
            return (0, Vec::new());
        };
        let index = if self.compact { 1 } else { index };
        let variant = &self.variants[index];
        let fields = match variant.kind {
            Payload::Unit => Vec::new(),
            Payload::Direct => vec![payload],
            Payload::Fields => (0..variant.fields.len())
                .map(|index| payload.take_field(index).expect("checked enum field"))
                .collect(),
        };
        (index, fields)
    }

    pub fn construct_checked(&self, index: usize, mut fields: Vec<DynamicValue>) -> DynamicValue {
        let variant = &self.variants[index];
        assert_eq!(
            fields.len(),
            variant.fields.len(),
            "checked enum field count"
        );
        let payload = match variant.kind {
            Payload::Unit => {
                DynamicValue::from_rust(variant.payload.clone(), ()).expect("checked unit layout")
            }
            Payload::Direct => fields.pop().expect("checked direct enum field"),
            Payload::Fields => DynamicValue::record(variant.payload.clone(), fields)
                .expect("checked enum field layouts"),
        };
        DynamicValue::variant(self.layout.clone(), index, payload)
            .expect("checked enum variant layout")
    }
}
