//! Enum constructors are imported members, never free-function declarations.
use super::*;

pub fn standard_variant_type(path: &str) -> Option<Type> {
    let (owner, member) = rils_builtins::builtin_variant(path)?;
    let declaration = builtin_enum_declarations()
        .iter()
        .find(|item| item.name == owner.path)?;
    let variant = declaration.variants.iter().find(|variant| match variant {
        crate::ast::EnumVariant::Unit { name, .. }
        | crate::ast::EnumVariant::Tuple { name, .. }
        | crate::ast::EnumVariant::Record { name, .. } => name == member.name,
    })?;
    let arguments = owner
        .type_parameters
        .iter()
        .map(|name| Type::Variable((*name).into()))
        .collect::<Vec<_>>();
    let result = Type::from_builtin_name(owner.path, &arguments).unwrap_or_else(|| Type::Named {
        name: owner.path.into(),
        arguments,
    });
    match variant {
        crate::ast::EnumVariant::Unit { .. } => Some(result),
        crate::ast::EnumVariant::Tuple { fields, .. } => {
            Some(Type::function(fields.clone(), result))
        }
        crate::ast::EnumVariant::Record { .. } => None,
    }
}
