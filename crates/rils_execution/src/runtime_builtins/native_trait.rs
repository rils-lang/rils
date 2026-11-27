//! Resolve native trait methods by receiver type and declared trait identity.

use crate::{Type, Value};

mod result;

pub fn native_owned_trait_symbol(ty: &Type, required: &Type, method: &str) -> Option<&'static str> {
    let Type::Named { name, .. } = required else {
        return None;
    };
    let name = rils_frontend::standard_library::builtin_trait_name(name)?;
    let member = rils_frontend::standard_library::builtin_trait_member_for_type(ty, name, method)?;
    (member.receiver == Some(rils_builtins::ReceiverMode::Owned))
        .then_some(member.native_symbol)
        .flatten()
}

/// A custom native receiver may implement a declared trait without belonging to
/// a standard-library type. Its own descriptor remains the implementation table.
pub(super) fn call_registered_trait(
    symbol: &str,
    arguments: &[Value],
) -> Option<Result<Value, String>> {
    let (owner, member) = rils_builtins::native_member_owner(symbol)?;
    (owner.kind == rils_builtins::BuiltinKind::Trait)
        .then(|| checked_registered_member(owner, member, arguments))
}

pub(super) fn checked_registered_member(
    owner: &rils_builtins::BuiltinDeclaration,
    member: &rils_builtins::BuiltinMember,
    arguments: &[Value],
) -> Result<Value, String> {
    let value = call_registered_member(owner, member, arguments)?;
    let signature = member
        .signature
        .ok_or("native trait method has no signature")?;
    result::validate(signature.result, &value)
        .map_err(|error| format!("native method `{}::{}` {error}", owner.path, member.name))?;
    Ok(value)
}

pub(super) fn call_registered_member(
    owner: &rils_builtins::BuiltinDeclaration,
    member: &rils_builtins::BuiltinMember,
    arguments: &[Value],
) -> Result<Value, String> {
    let arity = member
        .signature
        .ok_or("registered native method has no signature")?
        .parameters
        .len()
        + 1;
    if arguments.len() != arity {
        return Err(format!(
            "native method `{}::{}` expects {arity} arguments, found {}",
            owner.path,
            member.name,
            arguments.len()
        ));
    }
    let reference = arguments[0]
        .as_reference()
        .ok_or("registered native method requires a borrowed receiver")?;
    match member.receiver {
        Some(rils_builtins::ReceiverMode::Mutable) if !reference.mutable => {
            return Err("registered native method requires `&mut self`".into());
        }
        Some(rils_builtins::ReceiverMode::Mutable | rils_builtins::ReceiverMode::Shared) => {}
        _ => return Err("registered borrowed call requires a reference receiver".into()),
    }
    let trait_name = member
        .trait_name
        .or_else(|| (owner.kind == rils_builtins::BuiltinKind::Trait).then_some(owner.path));
    let key = match trait_name {
        Some(trait_name) => format!("{trait_name}::{}", member.name),
        None => member.name.into(),
    };
    reference.call_native(&key, &arguments[1..])
}
