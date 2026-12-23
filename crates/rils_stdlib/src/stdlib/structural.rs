//! Trait requirements for language types without a named standard-library owner.
use rils_syntax::Type;
mod output;

pub fn structural_trait_requirements(target: &Type, required: &Type) -> Option<Vec<Type>> {
    let Type::Named { name, arguments } = required else {
        return None;
    };
    let trait_name = name.rsplit("::").next()?;
    if matches!(trait_name, "PartialEq" | "PartialOrd")
        && let [argument] = arguments.as_slice()
    {
        let is_text = |ty: &Type| {
            matches!(ty, Type::String | Type::Str)
                || matches!(
                    ty,
                    Type::Reference {
                        mutable: false,
                        inner
                    } if matches!(inner.as_ref(), Type::Str | Type::String)
                )
        };
        if is_text(target) && is_text(argument) && target != argument {
            return Some(Vec::new());
        }
    }
    match trait_name {
        "PartialEq" | "PartialOrd" if matches!(arguments.as_slice(), [argument] if argument == target) =>
            {}
        "Eq" | "Ord" | "Hash" if arguments.is_empty() => {}
        _ => return None,
    }
    match target {
        Type::Tuple(elements) if matches!(trait_name, "PartialEq" | "Hash") => {
            Some(elements.clone())
        }
        Type::Array { element, .. } | Type::ArrayParameter { element, .. }
            if matches!(trait_name, "PartialEq" | "Hash") =>
        {
            Some(vec![(**element).clone()])
        }
        Type::Reference { inner, .. } => Some(vec![(**inner).clone()]),
        _ => None,
    }
}
