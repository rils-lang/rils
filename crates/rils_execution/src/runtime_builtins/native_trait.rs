//! Resolve native trait methods by receiver type and declared trait identity.

use crate::Type;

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
