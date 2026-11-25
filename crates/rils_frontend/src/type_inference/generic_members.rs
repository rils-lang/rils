//! Member signatures carried by generic receiver constraints.
use super::*;

impl Inferencer<'_> {
    pub(super) fn native_trait_member_type(&self, target: &Type, member: &str) -> Option<Type> {
        if matches!(target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return None;
        }
        let candidates = crate::standard_library::native_trait_method_candidates(member, |owner| {
            self.declaration_types.implements_trait(target, owner)
        });
        let [(owner, _)] = candidates.as_slice() else {
            return None;
        };
        crate::standard_library::builtin_trait_member_type(owner, target, member)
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
        let bounds = match target {
            Type::BoundVariable { bounds, .. } => bounds,
            Type::Variable(name) => match &self.lookup(name)?.ty {
                Type::BoundVariable { bounds, .. } => bounds,
                _ => return None,
            },
            _ => return None,
        };
        let bounds = bounds
            .iter()
            .map(|bound| self.syntax_type(bound))
            .collect::<Vec<_>>();
        let candidates = self
            .declaration_types
            .bound_member_candidates(&bounds, target, member);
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
}

impl Inferencer<'_> {
    pub(super) fn remember_bound_receiver(&mut self, id: ExprId, ty: &Type) {
        let mut receiver = ty;
        while let Type::Reference { inner, .. } = receiver {
            receiver = inner;
        }
        let receiver = match receiver {
            Type::Variable(name) => self.lookup(name).map(|binding| binding.ty.clone()),
            Type::BoundVariable { .. } => Some(receiver.clone()),
            _ => None,
        };
        if let Some(receiver @ Type::BoundVariable { .. }) = receiver {
            // The document view no longer has this body's module or import scope.
            let receiver = self.syntax_type(&receiver);
            let receiver = self.resolve_type(&receiver);
            self.result.bound_receivers.insert(id, receiver);
        }
    }
}
