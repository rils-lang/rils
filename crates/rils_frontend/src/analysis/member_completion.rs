//! Completion data comes from the same instantiated declarations as type checking.
use super::*;

impl DocumentAnalysis {
    /// Bound-owned methods retain their trait instance and substituted signature.
    pub fn bound_trait_members_at(&self, source: SourceId, end: usize) -> &[(Type, String, Type)] {
        let Some((id, _)) = self.typeck_results.expression_type_ending_at(source, end) else {
            return &[];
        };
        self.bound_trait_members.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(super) fn collect_member_completions<'a>(
        &mut self,
        declaration_types: &crate::semantic::DeclarationTypeResolver,
        types: impl Iterator<Item = &'a Type>,
    ) {
        for ty in types {
            let ty = match ty {
                Type::Reference { inner, .. } => inner.as_ref(),
                ty => ty,
            };
            if self.native_trait_members.contains_key(ty) {
                continue;
            }
            let mut members = Vec::new();
            if matches!(ty, Type::Named { name, .. } if declaration_types.is_declared_type(name)) {
                self.native_trait_members.insert(ty.clone(), members);
                continue;
            }
            if !ty.is_concrete_type() {
                self.native_trait_members.insert(ty.clone(), members);
                continue;
            }
            for declaration in rils_builtins::BUILTINS
                .iter()
                .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
            {
                for member in declaration
                    .members
                    .iter()
                    .filter(|member| member.receiver.is_some() && member.native_symbol.is_some())
                {
                    let candidates = crate::standard_library::native_trait_method_candidates(
                        member.name,
                        |owner| declaration_types.implements_trait(ty, owner),
                    );
                    if let [(owner, _)] = candidates.as_slice()
                        && declaration_types
                            .member_candidates(ty, member.name)
                            .is_none_or(|available| {
                                available
                                    .iter()
                                    .filter(|(_, result)| {
                                        *result == crate::semantic::TraitObligation::Satisfied
                                    })
                                    .count()
                                    == 1
                            })
                    {
                        members.push((owner.clone(), member.name.to_owned()));
                    }
                }
            }
            members.sort();
            members.dedup();
            self.native_trait_members.insert(ty.clone(), members);
        }
    }
}
