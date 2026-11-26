//! Interpreter and host calls resolve their symbolic constructors to the same indexed plan as bytecode.
use super::*;
use crate::ast::EnumVariant;

pub(super) struct EnumSchema<'a> {
    pub variants: &'a [EnumVariant],
    pub nominal: Option<&'a EnumType>,
}

impl TypedStorageContext<'_> {
    pub(super) fn enum_schema(&self, ty: &Type) -> Result<EnumSchema<'_>, String> {
        if let Some((owner, _)) = rils_frontend::standard_library::builtin_type_arguments(ty) {
            let definition = rils_frontend::standard_library::builtin_enum_declarations()
                .iter()
                .find(|def| def.name == owner.path)
                .ok_or("missing native enum declaration")?;
            return Ok(EnumSchema {
                variants: &definition.variants,
                nominal: None,
            });
        }
        let Type::Named { name, .. } = ty else {
            return Err(format!("{ty} is not an enum declaration"));
        };
        let def = self
            .enums
            .iter()
            .find(|def| &def.name == name)
            .ok_or_else(|| format!("no enum declaration for {ty}"))?;
        Ok(EnumSchema {
            variants: &def.variants,
            nominal: Some(def),
        })
    }

    fn named_variant(&self, ty: &Type, name: &str) -> Result<(usize, &EnumVariant), String> {
        self.enum_schema(ty)?
            .variants
            .iter()
            .enumerate()
            .find(|(_, entry)| super::super::enum_variant_name(entry) == name)
            .ok_or_else(|| format!("enum {ty} has no variant {name}"))
    }

    pub fn construct_record(
        &self,
        ty: &Type,
        variant: Option<&str>,
        mut fields: HashMap<String, Value>,
    ) -> Result<Value, String> {
        let (index, declared) = if let Some(variant) = variant {
            let (index, EnumVariant::Record { fields, .. }) = self.named_variant(ty, variant)?
            else {
                return Err(format!("{ty}::{variant} is not a record variant"));
            };
            (Some(index), fields.as_slice())
        } else {
            let Type::Named { name, .. } = ty else {
                return Err(format!("{ty} is not a struct declaration"));
            };
            let def = self
                .structs
                .iter()
                .find(|def| &def.name == name)
                .ok_or_else(|| format!("no struct declaration for {ty}"))?;
            if def.opaque_native {
                return Err(format!("cannot construct opaque type {ty} from fields"));
            }
            (None, def.fields.as_slice())
        };
        if fields.len() != declared.len() {
            return Err(format!("record {ty} fields do not match its declaration"));
        }
        let values = declared
            .iter()
            .map(|field| {
                fields
                    .remove(&field.name)
                    .ok_or_else(|| format!("record constructor is missing field {}", field.name))
            })
            .collect::<Result<_, _>>()?;
        self.bind_constructor(ty, index)?.construct(values)
    }

    pub fn construct_tuple_variant(
        &self,
        ty: &Type,
        variant: &str,
        fields: Vec<Value>,
    ) -> Result<Value, String> {
        let (index, entry) = self.named_variant(ty, variant)?;
        if !matches!(entry, EnumVariant::Tuple {fields: declared, ..} if fields.len() == declared.len())
        {
            return Err(format!(
                "invalid tuple variant arguments for {ty}::{variant}"
            ));
        }
        self.bind_constructor(ty, Some(index))?.construct(fields)
    }

    pub fn construct_unit_variant(&self, ty: &Type, variant: &str) -> Result<Value, String> {
        let (index, entry) = self.named_variant(ty, variant)?;
        if !matches!(entry, EnumVariant::Unit { .. }) {
            return Err(format!("{ty}::{variant} is not a unit variant"));
        }
        self.bind_constructor(ty, Some(index))?
            .construct(Vec::new())
    }
}
