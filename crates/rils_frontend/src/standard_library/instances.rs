//! Declaration-owned native instance restrictions and syntax construction.
use super::*;

pub fn builtin_instance_supported(
    declaration: &rils_builtins::BuiltinDeclaration,
    ty: &Type,
) -> bool {
    declaration.native_instances.is_empty()
        || declaration
            .native_instances
            .iter()
            .any(|pattern| resolve_type_pattern(*pattern) == *ty)
}

pub fn syntax_constructor(
    role: &str,
) -> Option<(
    &'static rils_builtins::BuiltinDeclaration,
    &'static rils_builtins::BuiltinMember,
)> {
    let mut entries = rils_builtins::BUILTINS.iter().flat_map(|owner| {
        owner
            .syntax_constructors
            .iter()
            .filter_map(move |(name, symbol)| {
                (*name == role)
                    .then(|| {
                        owner
                            .members
                            .iter()
                            .find(|m| m.native_symbol == Some(*symbol))
                            .map(|m| (owner, m))
                    })
                    .flatten()
            })
    });
    let entry = entries.next()?;
    entries.next().is_none().then_some(entry)
}

pub fn syntax_constructor_type(role: &str, arguments: &[Type]) -> Option<Type> {
    let (owner, member) = syntax_constructor(role)?;
    let signature = member.signature?;
    if signature.parameters.len() != arguments.len() {
        return None;
    }
    let mut bindings = HashMap::new();
    for (pattern, actual) in signature.parameters.iter().zip(arguments) {
        match pattern {
            rils_builtins::TypePattern::Generic(name)
            | rils_builtins::TypePattern::BoundGeneric { name, .. } => {
                if let Some(previous) = bindings.insert(*name, actual.clone())
                    && previous != *actual
                {
                    return None;
                }
            }
            _ if resolve_type_pattern(*pattern) == *actual => {}
            _ => return None,
        }
    }
    Some(Type::Named {
        name: owner.path.into(),
        arguments: owner
            .type_parameters
            .iter()
            .map(|p| bindings.get(p).cloned())
            .collect::<Option<_>>()?,
    })
}
