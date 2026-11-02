//! Resolve associated values and callable signatures from the shared catalog.

use super::*;

/// The type of an associated path. Constants are values; callable members
/// retain an explicit receiver parameter when referenced through their type.
pub fn builtin_associated_member_type(owner: &Type, name: &str) -> Option<Type> {
    let member = builtin_member_for_type(owner, name)?;
    if member.kind == rils_builtins::BuiltinMemberKind::Constant {
        let (_, self_type, generics) = builtin_owner(owner)?;
        return Some(resolve_member_pattern(
            member.value_type?,
            &self_type,
            &generics,
        ));
    }
    let Type::Function {
        parameters: Some(mut parameters),
        return_type,
    } = builtin_member_type(owner, name)?
    else {
        return None;
    };
    if let Some(receiver) = member.receiver {
        parameters.insert(
            0,
            match receiver {
                rils_builtins::ReceiverMode::Owned => owner.clone(),
                mode => Type::Reference {
                    mutable: mode == rils_builtins::ReceiverMode::Mutable,
                    inner: Box::new(owner.clone()),
                },
            },
        );
    }
    Some(Type::function(parameters, *return_type))
}
