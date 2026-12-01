//! Formatting contracts supplied by standard-library declarations.
use crate::{format::FormatKind, types::Type};

pub fn implements(ty: &Type, required: &str, nominal: &impl Fn(&Type, &str) -> bool) -> bool {
    let kind = match required {
        "Debug" => FormatKind::Debug,
        "Display" => FormatKind::Display,
        _ => return false,
    };
    supports(ty, kind, &|ty, _| nominal(ty, required))
}

pub fn supports(ty: &Type, kind: FormatKind, nominal: &impl Fn(&Type, FormatKind) -> bool) -> bool {
    if let Type::Reference { inner, .. } = ty {
        return supports(inner, kind, nominal);
    }
    if let Type::BoundVariable { bounds, .. } = ty {
        return rils_builtins::format_capabilities::trait_name(kind).is_some_and(|required| bounds.iter().any(|bound| matches!(bound, Type::Named { name, arguments } if arguments.is_empty() && crate::standard_library::builtin_trait_name(name) == Some(required))));
    }
    rils_builtins::format_capabilities::requirements(ty, kind)
        .map(|children| children.iter().all(|child| supports(child, kind, nominal)))
        .unwrap_or_else(|| nominal(ty, kind))
}
