//! Validate known return structure without inventing a native receiver's generics.
use crate::{Type, Value};

pub(super) fn validate(pattern: rils_builtins::TypePattern, value: &Value) -> Result<(), String> {
    let actual = Type::of_value(value).ok_or("returned a value without a type")?;
    let expected = shape(pattern);
    crate::types::infer_generic_arguments(&expected, &actual, &mut Default::default())
        .map_err(|_| format!("must return {expected}, found {actual}"))
}

fn shape(pattern: rils_builtins::TypePattern) -> Type {
    let mut ty = rils_frontend::standard_library::resolve_type_pattern(pattern);
    erase_unresolved(&mut ty);
    ty
}

fn erase_unresolved(ty: &mut Type) {
    match ty {
        Type::Variable(_) | Type::BoundVariable { .. } | Type::Associated { .. } => {
            *ty = Type::Unknown;
        }
        Type::Tuple(fields)
        | Type::Named {
            arguments: fields, ..
        } => {
            for field in fields {
                erase_unresolved(field);
            }
        }
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Option(element)
        | Type::Reference { inner: element, .. } => erase_unresolved(element),
        Type::Result(ok, error) => {
            erase_unresolved(ok);
            erase_unresolved(error);
        }
        Type::Function {
            parameters,
            return_type,
        } => {
            if let Some(parameters) = parameters {
                for parameter in parameters {
                    erase_unresolved(parameter);
                }
            }
            erase_unresolved(return_type);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_trait_result.rs"]
mod tests;
