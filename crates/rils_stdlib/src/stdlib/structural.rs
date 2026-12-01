//! Trait requirements for language types without a named standard-library owner.
use rils_syntax::Type;
mod output;

pub fn structural_trait_requirements(target: &Type, required: &Type) -> Option<Vec<Type>> {
    let Type::Named { name, arguments } = required else {
        return None;
    };
    let trait_name = name.rsplit("::").next()?;
    match trait_name {
        "PartialEq" if matches!(arguments.as_slice(), [argument] if argument == target) => {}
        "Hash" if arguments.is_empty() => {}
        _ => return None,
    }
    match target {
        Type::Tuple(elements) => Some(elements.clone()),
        Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
            Some(vec![(**element).clone()])
        }
        Type::Reference { inner, .. } if trait_name == "PartialEq" => Some(vec![(**inner).clone()]),
        _ => None,
    }
}
