//! Member signatures carried by generic receiver constraints.
use super::*;

impl Inferencer<'_> {
    pub(super) fn native_trait_member_type(&self, target: &Type, member: &str) -> Option<Type> {
        let is_declared = matches!(target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name));
        let candidates: Vec<_> =
            crate::standard_library::native_trait_method_candidates(member, |owner| {
                self.declaration_types.implements_trait(target, owner)
            })
            .into_iter()
            .filter(|(_, decl)| !is_declared || (!decl.required && decl.native_bridge))
            .collect();
        let [(owner, _)] = candidates.as_slice() else {
            return None;
        };
        let mut signature =
            crate::standard_library::builtin_trait_member_type(owner, target, member)?;
        if crate::standard_library::builtin_trait_name(owner) == Some("Iterator")
            && let Some(inner) = crate::standard_library::iterator_copied_or_cloned_item(
                &self.declaration_types,
                target,
                member,
            )
        {
            signature = signature.substitute(&HashMap::from([("T".into(), inner)]));
        }
        Some(self.syntax_type(&signature))
    }

    pub(super) fn selected_member_type(
        &self,
        target: &Type,
        member: &str,
        bound: bool,
    ) -> Option<Type> {
        let target = self.declaration_types.resolve_canonical(target);
        let candidates = self.declaration_types.member_candidates(&target, member)?;
        let mut eligible = candidates
            .iter()
            .filter(|(_, result)| *result == crate::semantic::TraitObligation::Satisfied);
        let Some((required, _)) = eligible.next() else {
            return Some(Type::Unknown);
        };
        if eligible.next().is_some() {
            return Some(Type::Unknown);
        }
        if !matches!(required, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            if !bound
                && let Type::Named { name, .. } = required
                && let Some(trait_name) = crate::standard_library::builtin_trait_name(name)
                && let Some(decl) = rils_builtins::builtin_member(trait_name, member)
                    .filter(|m| !m.required && m.native_bridge)
                && let Some(Type::Function {
                    parameters: Some(mut parameters),
                    return_type,
                }) = self
                    .declaration_types
                    .trait_member_type(required, &target, member)
            {
                if let Some(receiver) = decl.receiver {
                    parameters.insert(
                        0,
                        match receiver {
                            rils_builtins::ReceiverMode::Owned => target.clone(),
                            rils_builtins::ReceiverMode::Shared
                            | rils_builtins::ReceiverMode::Mutable => Type::Reference {
                                mutable: receiver == rils_builtins::ReceiverMode::Mutable,
                                inner: Box::new(target.clone()),
                            },
                        },
                    );
                }
                return Some(
                    self.declaration_types
                        .resolve_canonical(&Type::function(parameters, *return_type)),
                );
            }
            return None;
        }
        let mut signature = self
            .declaration_types
            .trait_member_type(required, &target, member)?;
        if bound
            && let Type::Function {
                parameters: Some(parameters),
                ..
            } = &mut signature
            && !parameters.is_empty()
        {
            parameters.remove(0);
        }
        Some(self.declaration_types.resolve_canonical(&signature))
    }

    pub(super) fn bound_member_type(&self, target: &Type, member: &str) -> Option<Type> {
        let receiver = self.bound_receiver(target)?;
        let Type::BoundVariable { bounds, .. } = &receiver else {
            return None;
        };
        let candidates = self
            .declaration_types
            .bound_member_candidates(bounds, &receiver, member);
        if candidates.is_empty() {
            return self.blanket_member_type(&receiver, member);
        }
        let [(owner, signature)] = candidates.as_slice() else {
            return None;
        };
        let mut signature = signature.clone();
        if let Type::Named { name, .. } = owner {
            if self.declaration_types.is_declared_type(name)
                && let Type::Function {
                    parameters: Some(parameters),
                    ..
                } = &mut signature
                && !parameters.is_empty()
            {
                parameters.remove(0);
            }
        }
        Some(signature)
    }
    /// The receiver of a projection can reduce to a bounded parameter through
    /// a blanket impl (for example IntoIter = I for I: Iterator).
    pub(super) fn bound_receiver(&self, ty: &Type) -> Option<Type> {
        let receiver = match ty {
            Type::Variable(name) => self.lookup(name)?.ty.clone(),
            Type::BoundVariable { .. } => ty.clone(),
            Type::Associated { .. } => {
                let with_bounds = calls::map_type(ty, &mut |ty| {
                    let Type::Variable(name) = ty else {
                        return None;
                    };
                    let binding = &self.lookup(name)?.ty;
                    matches!(binding, Type::BoundVariable { .. }).then(|| self.syntax_type(binding))
                });
                self.declaration_types.resolve_canonical(&with_bounds)
            }
            _ => return None,
        };
        matches!(receiver, Type::BoundVariable { .. }).then(|| self.syntax_type(&receiver))
    }

    pub(super) fn remember_bound_receiver(&mut self, id: ExprId, ty: &Type) {
        let mut receiver = ty;
        while let Type::Reference { inner, .. } = receiver {
            receiver = inner;
        }
        if let Some(receiver) = self.bound_receiver(receiver) {
            // The document view no longer has this body's module or import scope.
            let receiver = self.resolve_type(&receiver);
            self.result.bound_receivers.insert(id, receiver);
        }
    }
}
