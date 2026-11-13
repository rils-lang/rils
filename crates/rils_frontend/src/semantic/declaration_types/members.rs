//! Source member eligibility shares the trait obligation solver.
use super::*;

impl DeclarationTypeResolver {
    pub fn has_field(&self, target: &Type, field: &str) -> bool {
        matches!(target, Type::Named { name, .. } if self.fields.get(name).is_some_and(|fields| fields.contains(field)))
    }

    /// Inherent methods take precedence over trait methods with the same name.
    pub fn has_inherent_method(&self, target: &Type, member: &str) -> bool {
        self.inherent_methods
            .iter()
            .any(|(pattern, methods, module)| {
                methods.iter().any(|name| name == member)
                    && crate::types::infer_generic_arguments(
                        &self.resolve(pattern, module),
                        target,
                        &mut HashMap::new(),
                    )
                    .is_ok()
            })
    }

    /// Matching source traits, with concrete obligations evaluated before selection.
    /// None leaves inherent methods and unresolved receiver types to their own lookup.
    pub fn member_candidates(
        &self,
        target: &Type,
        member: &str,
    ) -> Option<Vec<(Type, TraitObligation)>> {
        if matches!(target, Type::Unknown) {
            return None;
        }
        if self.has_inherent_method(target, member) {
            return None;
        }
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && crate::standard_library::builtin_member_for_type(target, member)
                .is_some_and(|method| method.receiver.is_some() && method.trait_name.is_none())
        {
            return None;
        }
        let candidates = self.implementations.iter().filter_map(|declaration| {
            if !declaration.methods.iter().any(|name| name == member) {
                return None;
            }
            let bindings = self.match_implementation(declaration, target, None)?;
            Some(
                self.resolve(&declaration.trait_type, &declaration.module)
                    .substitute(&bindings),
            )
        });
        let mut candidates = candidates
            .map(|required| {
                let result = self.trait_obligation(target, &required);
                (required, result)
            })
            .collect::<Vec<_>>();
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && crate::standard_library::builtin_member_for_type(target, member).is_none()
        {
            for (owner, _) in
                crate::standard_library::native_trait_method_candidates(member, |owner| {
                    self.implements_trait(target, owner)
                        || rils_builtins::structural_trait_requirements(target, &Type::named(owner))
                            .is_some()
                        || crate::standard_library::builtin_trait_name(owner).is_some_and(|name| {
                            crate::standard_library::builtin_implements_with(
                                target,
                                name,
                                |_, _| true,
                            )
                        })
                })
            {
                let already_present = candidates.iter().any(|(required, _)| {
                    matches!(required, Type::Named { name, .. }
                        if crate::standard_library::builtin_trait_name(name)
                            == crate::standard_library::builtin_trait_name(&owner))
                });
                if !already_present {
                    let required = Type::named(owner);
                    let result = self.trait_obligation(target, &required);
                    candidates.push((required, result));
                }
            }
        }
        candidates.sort_by_key(|(required, _)| required.to_string());
        candidates.dedup();
        (!candidates.is_empty()).then_some(candidates)
    }

    /// A nominal runtime method table retains trait names; recover full trait
    /// arguments from its source declaration before checking eligibility.
    pub fn member_candidate_available(&self, target: &Type, member: &str, owner: &str) -> bool {
        self.member_candidates(target, member)
            .is_none_or(|candidates| {
                candidates.iter().any(|(required, result)| {
                    matches!(required, Type::Named { name, .. } if name == owner)
                        && *result == TraitObligation::Satisfied
                })
            })
    }
}
