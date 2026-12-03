//! Source member eligibility shares the trait obligation solver.
use super::*;

impl DeclarationTypeResolver {
    /// Instantiated source trait signatures for editor discovery.
    pub fn source_member_signatures(&self, receiver: &Type) -> Vec<(Type, String, Type)> {
        let names = self
            .implementations
            .iter()
            .filter(|declaration| declaration.builtin_id.is_none())
            .flat_map(|declaration| declaration.methods.iter())
            .collect::<HashSet<_>>();
        let mut members = Vec::new();
        for name in names {
            let target = self.member_target(receiver, name);
            let candidates = self.member_candidates(target, name).unwrap_or_default();
            let eligible = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied)
                .collect::<Vec<_>>();
            let [(required, _)] = eligible.as_slice() else {
                continue;
            };
            if self.source_trait_method(target, required, name).is_none()
                || self.trait_receiver_mode(required, name).is_none()
            {
                continue;
            }
            let Some(mut signature) = self.trait_member_type(required, target, name) else {
                continue;
            };
            if matches!(required, Type::Named { name, .. } if self.is_declared_type(name))
                && let Type::Function {
                    parameters: Some(parameters),
                    ..
                } = &mut signature
                && !parameters.is_empty()
            {
                parameters.remove(0);
            }
            members.push((
                required.clone(),
                name.clone(),
                self.resolve_canonical(&signature),
            ));
        }
        members.sort_by(|left, right| left.1.cmp(&right.1));
        members
    }

    /// Try an explicitly implemented reference Self before automatic dereference.
    /// Impl matching remains exact; coercion belongs to the call's receiver.
    pub fn member_target<'a>(&self, mut target: &'a Type, member: &str) -> &'a Type {
        while let Type::Reference { mutable, inner } = target {
            if !*mutable
                && member == "clone"
                && matches!(inner.as_ref(), Type::Str | Type::Slice(_))
            {
                break;
            }
            if self.implementations.iter().any(|declaration| {
                declaration.methods.iter().any(|name| name == member)
                    && self
                        .match_implementation(declaration, target, None)
                        .is_some()
            }) {
                break;
            }
            target = inner;
        }
        target
    }

    /// Resolve impl parameters supplied by method arguments, then prove the
    /// complete obligation. Receiver-only discovery must not invent those types.
    /// Returned signatures include the receiver as their first parameter.
    pub fn member_call_candidates(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
    ) -> Vec<(Type, Type)> {
        if self.has_field(target, member) || self.has_inherent_method(target, member) {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        for declaration in &self.implementations {
            let Some(mut bindings) = self.match_implementation(declaration, target, None) else {
                continue;
            };
            // Give unbound impl parameters a separate namespace before inserting
            // caller types; a caller's T must never become an inference variable.
            let mut pending = Vec::new();
            for parameter in &declaration.parameters {
                if !bindings.contains_key(&parameter.name) {
                    let fresh = format!("#member-impl:{}", parameter.name);
                    bindings.insert(parameter.name.clone(), Type::Variable(fresh.clone()));
                    pending.push(fresh);
                }
            }
            let required = self
                .resolve(&declaration.trait_type, &declaration.module)
                .substitute(&bindings);
            let required = self.trait_instance(target, &required).unwrap_or(required);
            let Some(Type::Function {
                mut parameters,
                return_type,
            }) = self.trait_member_type(&required, target, member)
            else {
                continue;
            };
            let Some(parameters) = parameters.as_mut() else {
                continue;
            };
            let Type::Named { name, .. } = &required else {
                continue;
            };
            if !self.is_declared_type(name) {
                let Some(mode) = crate::standard_library::builtin_trait_name(name)
                    .and_then(|owner| rils_builtins::builtin_member(owner, member))
                    .and_then(|method| method.receiver)
                else {
                    continue;
                };
                parameters.insert(
                    0,
                    match mode {
                        rils_builtins::ReceiverMode::Owned => target.clone(),
                        rils_builtins::ReceiverMode::Shared
                        | rils_builtins::ReceiverMode::Mutable => Type::Reference {
                            mutable: mode == rils_builtins::ReceiverMode::Mutable,
                            inner: Box::new(target.clone()),
                        },
                    },
                );
            }
            if parameters.len() != arguments.len() + 1 {
                continue;
            }
            let mut inferred = HashMap::new();
            if !parameters
                .iter()
                .skip(1)
                .zip(arguments)
                .all(|(expected, actual)| {
                    crate::types::infer_generic_arguments(expected, actual, &mut inferred).is_ok()
                })
            {
                continue;
            }
            inferred.retain(|name, _| pending.contains(name));
            if pending.iter().any(|name| !inferred.contains_key(name)) {
                continue;
            }
            let mut argument_check = super::impl_matching::ImplMatcher::new(&[]);
            if !parameters
                .iter()
                .skip(1)
                .zip(arguments)
                .all(|(expected, actual)| {
                    argument_check.argument_matches(&expected.substitute(&inferred), actual)
                })
            {
                continue;
            }
            let required = required.substitute(&inferred);
            if self.trait_obligation(target, &required) != TraitObligation::Satisfied {
                continue;
            }
            let signature = Type::function(parameters.clone(), *return_type).substitute(&inferred);
            candidates.push((required, signature));
        }
        for (required, result) in self.member_candidates(target, member).unwrap_or_default() {
            if result != TraitObligation::Satisfied
                || !matches!(&required, Type::Named { name, .. } if !self.is_declared_type(name))
                || self
                    .source_trait_method(target, &required, member)
                    .is_some()
            {
                continue;
            }
            let Some(Type::Function {
                parameters: Some(mut parameters),
                return_type,
            }) = self.trait_member_type(&required, target, member)
            else {
                continue;
            };
            let Some(mode) = self.trait_receiver_mode(&required, member) else {
                continue;
            };
            let mut matcher = super::impl_matching::ImplMatcher::new(&[]);
            if parameters.len() != arguments.len()
                || !parameters
                    .iter()
                    .zip(arguments)
                    .all(|(expected, actual)| matcher.argument_matches(expected, actual))
            {
                continue;
            }
            parameters.insert(
                0,
                match mode {
                    rils_builtins::ReceiverMode::Owned => target.clone(),
                    rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable => {
                        Type::Reference {
                            mutable: mode == rils_builtins::ReceiverMode::Mutable,
                            inner: Box::new(target.clone()),
                        }
                    }
                },
            );
            candidates.push((required, Type::function(parameters, *return_type)));
        }
        candidates.sort_by_key(|(required, _)| required.to_string());
        candidates.dedup();
        candidates
    }

    pub fn has_field(&self, mut target: &Type, field: &str) -> bool {
        while let Type::Reference { inner, .. } = target {
            target = inner;
        }
        matches!(target, Type::Named { name, .. } if self.fields.get(name).is_some_and(|fields| fields.members.contains_key(field)))
    }

    pub(crate) fn resolved_record_field(
        &self,
        mut target: &Type,
        field: &str,
    ) -> Option<crate::semantic::ResolvedField> {
        use crate::semantic::{NominalOwner, ResolvedField};
        while let Type::Reference { inner, .. } = target {
            target = inner;
        }
        let Type::Named { name, .. } = target else {
            return None;
        };
        if let Some(record) = self.fields.get(name) {
            let index = record.members.get(field)?.index;
            return Some(ResolvedField {
                owner: NominalOwner::Source {
                    name: record.name.clone(),
                    declaration: record.declaration,
                },
                index,
            });
        }
        if self.is_declared_type(name) {
            return None;
        }
        let member = crate::standard_library::builtin_member_for_type(target, field)?;
        if member.kind != rils_builtins::BuiltinMemberKind::Field {
            return None;
        }
        let record = crate::standard_library::builtin_struct_declarations()
            .iter()
            .find(|record| record.name == name)?;
        Some(ResolvedField {
            owner: NominalOwner::Builtin(record.name),
            index: record.fields.iter().position(|item| item.name == field)?,
        })
    }

    pub(crate) fn record_fields(&self, ty: &Type) -> Option<Vec<(String, Type)>> {
        let Type::Named { name, .. } = ty else {
            return None;
        };
        self.fields
            .contains_key(name)
            .then(|| self.inline_layouts.instantiated_fields(ty))
    }

    /// Inherent methods take precedence over trait methods with the same name.
    pub fn has_inherent_method(&self, target: &Type, member: &str) -> bool {
        self.inherent_methods.iter().any(|implementation| {
            implementation
                .matching_method(self, target, member)
                .is_some()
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
        // A source impl with a different trait argument can coexist with the
        // native implementation (for example i32: Add<Local> and Add<i32>).
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && let Some(member) = crate::standard_library::builtin_member_for_type(target, member)
            && member.receiver.is_some()
            && let Some(owner_trait) = member.trait_name
            && let Some((owner, self_type, generics)) =
                crate::standard_library::builtin_owner(target)
            && let Some(declaration) = rils_builtins::builtin(owner)
        {
            for implementation in declaration
                .trait_impls
                .iter()
                .filter(|implementation| implementation.trait_name == owner_trait)
            {
                let required = Type::Named {
                    name: owner_trait.into(),
                    arguments: implementation
                        .trait_arguments
                        .iter()
                        .map(|pattern| {
                            crate::standard_library::resolve_member_pattern(
                                *pattern, &self_type, &generics,
                            )
                        })
                        .collect(),
                };
                let required = self.trait_instance(target, &required).unwrap_or(required);
                let result = self.trait_obligation(target, &required);
                candidates.push((required, result));
            }
        }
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
