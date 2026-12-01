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
            .any(|pattern| instance_matches(&resolve_type_pattern(*pattern), ty))
}

// Numeric literals have a constrained family before their concrete type is
// fixed. Keep that inference variable in signatures while checking that a
// declared instance can satisfy it; ordinary unknown/generic types do not prove
// a finite native implementation.
fn instance_matches(instance: &Type, actual: &Type) -> bool {
    match (instance, actual) {
        (Type::Integer(_), Type::IntegerVariable(_) | Type::IntegerInference(_))
        | (Type::Float(_), Type::FloatVariable(_) | Type::FloatInference(_)) => true,
        (
            Type::Named { name, arguments },
            Type::Named {
                name: actual_name,
                arguments: actual_arguments,
            },
        ) => {
            name == actual_name
                && arguments.len() == actual_arguments.len()
                && arguments
                    .iter()
                    .zip(actual_arguments)
                    .all(|(instance, actual)| instance_matches(instance, actual))
        }
        _ => instance == actual,
    }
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
