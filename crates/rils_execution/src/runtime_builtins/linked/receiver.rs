use super::{Borrowed, Type, Value, native, native_trait};
use rils_builtins::{BuiltinDeclaration, BuiltinMember};
use rils_frontend::standard_library::{builtin_member_receiver_available, builtin_owner_name};
use std::collections::HashMap;

pub(super) struct TraitMethod {
    owner: &'static BuiltinDeclaration,
    member: &'static BuiltinMember,
    default: Option<Borrowed>,
    implementations: HashMap<&'static str, (&'static BuiltinMember, Borrowed)>,
}

impl TraitMethod {
    pub(super) fn link(
        owner: &'static BuiltinDeclaration,
        member: &'static BuiltinMember,
        default: Option<Borrowed>,
    ) -> Self {
        let implementations = rils_builtins::BUILTINS
            .iter()
            .filter_map(|ty| {
                let implementation = ty
                    .members
                    .iter()
                    .find(|m| m.trait_name == Some(owner.path) && m.name == member.name)?;
                Some((
                    ty.path,
                    (
                        implementation,
                        native::link_symbol(implementation.native_symbol?)?,
                    ),
                ))
            })
            .collect();
        Self {
            owner,
            member,
            default,
            implementations,
        }
    }

    pub(super) fn call(&self, arguments: &[Value]) -> Result<Value, String> {
        let selected = arguments.first().and_then(Type::of_value).and_then(|ty| {
            let &(member, call) = self.implementations.get(builtin_owner_name(&ty)?)?;
            builtin_member_receiver_available(&ty, member).then_some(call)
        });
        match selected.or(self.default) {
            Some(call) => call(arguments),
            None => native_trait::checked_registered_member(self.owner, self.member, arguments),
        }
    }
}
