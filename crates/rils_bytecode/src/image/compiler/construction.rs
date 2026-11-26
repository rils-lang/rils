//! MIR has evaluated the children in source order. Bind their registers to slots once.
use super::*;
use crate::ast::{EnumVariant, NamedField};

pub(super) enum Fields {
    Named(Vec<(String, usize)>),
    Tuple(Vec<usize>),
    Unit,
}

pub(super) fn encode(
    types: &[RuntimeType],
    destination: usize,
    type_id: usize,
    expected: Type,
    variant: Option<&str>,
    fields: Fields,
    span: Span,
) -> Result<Instruction, CompileError> {
    let invalid = || CompileError::new("constructor does not match its resolved declaration", span);
    let (owner, variant, fields) = match (types.get(type_id), variant, fields) {
        (Some(RuntimeType::Struct(def)), None, Fields::Named(fields)) if !def.opaque_native => (
            &def.name,
            None,
            order_fields(&def.fields, fields).ok_or_else(invalid)?,
        ),
        (Some(RuntimeType::Enum(def)), Some(name), fields) => {
            let (index, entry) = def
                .variants
                .iter()
                .enumerate()
                .find(|(_, entry)| crate::value::enum_variant_name(entry) == name)
                .ok_or_else(invalid)?;
            let fields = match (entry, fields) {
                (
                    EnumVariant::Record {
                        fields: declared, ..
                    },
                    Fields::Named(fields),
                ) => order_fields(declared, fields).ok_or_else(invalid)?,
                (
                    EnumVariant::Tuple {
                        fields: declared, ..
                    },
                    Fields::Tuple(fields),
                ) if declared.len() == fields.len() => fields,
                (EnumVariant::Unit { .. }, Fields::Unit) => Vec::new(),
                _ => return Err(invalid()),
            };
            (&def.name, Some(index), fields)
        }
        _ => return Err(invalid()),
    };
    let Type::Named { name, arguments } = expected else {
        return Err(invalid());
    };
    if &name != owner {
        return Err(invalid());
    }
    Ok(Instruction::Construct {
        destination,
        type_id,
        arguments,
        variant,
        fields,
    })
}

fn order_fields(declared: &[NamedField], fields: Vec<(String, usize)>) -> Option<Vec<usize>> {
    if declared.len() != fields.len() {
        return None;
    }
    let mut registers: HashMap<_, _> = fields.into_iter().collect();
    declared
        .iter()
        .map(|field| registers.remove(&field.name))
        .collect()
}
