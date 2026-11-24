//! Receiver ownership follows the selected declaration, including trait identity.
use super::*;
use rils_builtins::ReceiverMode;

#[derive(Clone, Debug)]
pub(super) struct InherentImplementation {
    pub target: Type,
    pub methods: HashMap<String, Option<ReceiverMode>>,
    pub module: Vec<String>,
}

pub(super) fn source_receiver(parameters: &[crate::ast::Parameter]) -> Option<ReceiverMode> {
    let receiver = parameters
        .first()
        .filter(|parameter| parameter.name == "self")?;
    Some(match receiver.type_annotation {
        Some(Type::Reference { mutable: true, .. }) => ReceiverMode::Mutable,
        Some(Type::Reference { mutable: false, .. }) => ReceiverMode::Shared,
        _ => ReceiverMode::Owned,
    })
}

impl DeclarationTypeResolver {
    /// Recover Self from the first argument of a trait-qualified call. An
    /// owned receiver can itself be a reference and keeps that reference.
    pub(crate) fn trait_call_self<'a>(
        &self,
        required: &Type,
        member: &str,
        argument: &'a Type,
    ) -> Option<&'a Type> {
        Some(
            match (self.trait_receiver_mode(required, member)?, argument) {
                (ReceiverMode::Shared | ReceiverMode::Mutable, Type::Reference { inner, .. }) => {
                    inner
                }
                _ => argument,
            },
        )
    }

    pub fn trait_receiver_mode(&self, required: &Type, member: &str) -> Option<ReceiverMode> {
        let Type::Named { name, .. } = required else {
            return None;
        };
        if let Some(declaration) = self.traits.get(name) {
            let method = declaration
                .methods
                .iter()
                .find(|method| method.name == member)?;
            return source_receiver(&method.parameters);
        }
        crate::standard_library::builtin_trait_name(name)
            .and_then(|owner| rils_builtins::builtin_member(owner, member))
            .and_then(|method| method.receiver)
    }

    /// Select by the concrete receiver and full trait instance. A missing or
    /// ambiguous method has no ownership effect inferred from its spelling.
    pub(crate) fn member_receiver_mode(
        &self,
        receiver: &Type,
        member: &str,
        arguments: Option<&[Type]>,
    ) -> Option<ReceiverMode> {
        let target = self.member_target(receiver, member);
        if self.has_field(target, member) {
            return None;
        }
        if self.has_inherent_method(target, member) {
            let mut methods = self.inherent_methods.iter().filter_map(|implementation| {
                let mode = implementation.methods.get(member)?;
                crate::types::infer_generic_arguments(
                    &self.resolve(&implementation.target, &implementation.module),
                    target,
                    &mut HashMap::new(),
                )
                .ok()?;
                Some(*mode)
            });
            let mode = methods.next()?;
            return methods.next().is_none().then_some(mode).flatten();
        }
        if let Some((_, mode)) = self.builtin_impl_method(receiver, None, member) {
            return Some(mode);
        }
        if let Type::BoundVariable { bounds, .. } = target {
            let candidates = self.bound_member_candidates(bounds, target, member);
            let [(required, _)] = candidates.as_slice() else {
                return None;
            };
            return self.trait_receiver_mode(required, member);
        }
        if let Some(candidates) = self.member_candidates(target, member) {
            let mut eligible = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied);
            if let Some((required, _)) = eligible.next() {
                return if eligible.next().is_none() {
                    self.trait_receiver_mode(required, member)
                } else {
                    None
                };
            }
            if let Some(arguments) = arguments {
                let candidates = self.member_call_candidates(target, member, arguments);
                let [(required, _)] = candidates.as_slice() else {
                    return None;
                };
                return self.trait_receiver_mode(required, member);
            }
            return None;
        }
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name)) {
            return crate::standard_library::builtin_receiver_mode(receiver, member);
        }
        None
    }
}
