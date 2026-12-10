//! Conditional item requirements and type projections for native `Iterator` defaults.

use crate::{
    semantic::{DeclarationTypeResolver, TraitObligation},
    types::Type,
};

/// Resolves `<receiver as core::iter::Iterator>::Item` for built-in, user-defined,
/// and generic bounded iterators.
pub fn iterator_item_type(declarations: &DeclarationTypeResolver, receiver: &Type) -> Option<Type> {
    let mut target = receiver;
    while let Type::Reference { inner, .. } = target {
        target = inner;
    }
    let projected = declarations.resolve_canonical(&Type::Associated {
        base: Box::new(target.clone()),
        trait_name: Some("core::iter::Iterator".into()),
        trait_arguments: Vec::new(),
        name: "Item".into(),
        arguments: Vec::new(),
    });
    if !matches!(projected, Type::Associated { .. } | Type::Unknown) {
        return Some(projected);
    }
    super::builtin_iterator_item_type(target).map(|ty| declarations.resolve_canonical(&ty))
}

/// For `Iterator::copied` and `Iterator::cloned`, extracts `T` from `Item = &T`.
pub fn iterator_copied_or_cloned_item(
    declarations: &DeclarationTypeResolver,
    receiver: &Type,
    method: &str,
) -> Option<Type> {
    if !matches!(method, "copied" | "cloned") {
        return None;
    }
    let Type::Reference {
        mutable: false,
        inner,
    } = iterator_item_type(declarations, receiver)?
    else {
        return None;
    };
    Some(*inner)
}

fn is_checkable_item(ty: &Type) -> bool {
    match ty {
        Type::BoundVariable { name, .. } => !name.starts_with('@'),
        Type::Reference { inner, .. } => is_checkable_item(inner),
        other => other.is_concrete_type(),
    }
}

/// Returns a compile-time diagnostic when `receiver` does not satisfy the extra
/// `Self::Item` contract of `Iterator::{min, max, flatten, copied, cloned}`.
pub fn iterator_native_method_error(
    declarations: &DeclarationTypeResolver,
    receiver: &Type,
    method: &str,
) -> Option<String> {
    if !matches!(method, "min" | "max" | "flatten" | "copied" | "cloned") {
        return None;
    }
    let item = iterator_item_type(declarations, receiver)?;
    match method {
        "min" | "max" => {
            if is_checkable_item(&item)
                && declarations.trait_obligation(&item, &Type::named("core::cmp::Ord"))
                    != TraitObligation::Satisfied
            {
                return Some(format!(
                    "type `{item}` does not implement required trait `Ord` for method `{method}`"
                ));
            }
        }
        "flatten" => {
            if is_checkable_item(&item)
                && declarations.trait_obligation(&item, &Type::named("core::iter::IntoIterator"))
                    != TraitObligation::Satisfied
            {
                return Some(format!(
                    "type `{item}` does not implement required trait `IntoIterator` for method `flatten`"
                ));
            }
        }
        "copied" | "cloned" => {
            let (required_trait, short_trait) = if method == "copied" {
                ("core::clone::Copy", "Copy")
            } else {
                ("core::clone::Clone", "Clone")
            };
            match &item {
                Type::Reference {
                    mutable: false,
                    inner,
                } => {
                    if is_checkable_item(inner)
                        && declarations.trait_obligation(inner, &Type::named(required_trait))
                            != TraitObligation::Satisfied
                    {
                        return Some(format!(
                            "type `{inner}` does not implement required trait `{short_trait}` for method `{method}`"
                        ));
                    }
                }
                other if is_checkable_item(other) => {
                    return Some(format!(
                        "method `{method}` requires an iterator over immutable references `&T`, found `{other}`"
                    ));
                }
                _ => {}
            }
        }
        _ => {}
    }
    None
}
