//! Field obligations declared by registered standard-library derives.
use super::*;

pub(super) fn for_implementation(
    statements: &[Stmt],
    target: &Type,
    trait_name: &str,
    span: crate::Span,
) -> Vec<Type> {
    let Type::Named { name, .. } = target else {
        return Vec::new();
    };
    let trait_name = trait_name.rsplit("::").next().unwrap_or(trait_name);
    let Some(definition) = rils_builtins::NATIVE_DERIVES
        .iter()
        .find(|item| item.name == trait_name)
    else {
        return Vec::new();
    };
    let derived = statements.iter().any(|statement| match statement {
        Stmt::Struct {
            name: owner,
            attributes,
            span: origin,
            ..
        }
        | Stmt::Enum {
            name: owner,
            attributes,
            span: origin,
            ..
        } => {
            owner == name
                && *origin == span
                && attributes.iter().any(|attribute| {
                    attribute.path == ["derive"]
                        && attribute
                            .arguments
                            .iter()
                            .any(|argument| argument == &[trait_name])
                })
        }
        _ => false,
    });
    if derived {
        definition
            .field_traits
            .iter()
            .map(|name| Type::named(*name))
            .collect()
    } else {
        Vec::new()
    }
}
