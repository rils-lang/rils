//! Completion data comes from the same instantiated declarations as type checking.
use super::*;

#[derive(Clone, Debug, Default)]
pub struct ReceiverMemberCompletions {
    pub inherent: Vec<(String, String)>,
    pub fields: Vec<(String, Type)>,
    pub declared_traits: Vec<(Type, String, Type)>,
    pub native_traits: Vec<(String, String)>,
    unsatisfied_builtins: HashMap<Type, Vec<String>>,
}

impl ReceiverMemberCompletions {
    pub fn builtin_member_available(&self, receiver: &Type, member: &str) -> bool {
        let key = match receiver {
            Type::Reference { inner, .. } => inner.as_ref(),
            other => other,
        };
        !self
            .unsatisfied_builtins
            .get(key)
            .is_some_and(|blocked| blocked.iter().any(|name| name == member))
    }
}

pub(crate) fn declared_fields_for(
    declaration_types: &crate::semantic::DeclarationTypeResolver,
    receiver: &Type,
) -> Vec<(String, Type)> {
    let ty = match receiver {
        Type::Reference { inner, .. } => inner.as_ref(),
        ty => ty,
    };
    let field_ty = declaration_types.peel_deref_chain(ty);
    match &field_ty {
        Type::Tuple(items) => items
            .iter()
            .enumerate()
            .map(|(index, ty)| (index.to_string(), ty.clone()))
            .collect(),
        Type::Named { name, .. } if !declaration_types.is_declared_type(name) => {
            crate::standard_library::builtin_named_declaration(name)
                .into_iter()
                .flat_map(|owner| owner.members)
                .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
                .filter_map(|member| {
                    let ty = crate::standard_library::builtin_member_type(&field_ty, member.name)?;
                    Some((member.name.to_owned(), ty))
                })
                .collect()
        }
        _ => declaration_types
            .inline_layouts()
            .instantiated_fields(&field_ty)
            .into_iter()
            .filter(|(name, _)| declaration_types.has_field(&field_ty, name))
            .map(|(name, ty)| (name, declaration_types.resolve_canonical(&ty)))
            .collect(),
    }
}

/// Compute dot-completion candidates for a single receiver type on demand.
pub fn member_completions_for(
    declaration_types: &crate::semantic::DeclarationTypeResolver,
    receiver: &Type,
) -> ReceiverMemberCompletions {
    let mut unsatisfied_builtins = HashMap::new();
    let (inherent, fields, declared_traits, native_traits) =
        compute_receiver_completions(declaration_types, receiver, &mut unsatisfied_builtins);
    ReceiverMemberCompletions {
        inherent,
        fields,
        declared_traits,
        native_traits,
        unsatisfied_builtins,
    }
}

type ReceiverCompletionTuple = (
    Vec<(String, String)>,
    Vec<(String, Type)>,
    Vec<(Type, String, Type)>,
    Vec<(String, String)>,
);

fn compute_receiver_completions(
    declaration_types: &crate::semantic::DeclarationTypeResolver,
    receiver: &Type,
    unsatisfied_builtin_members: &mut HashMap<Type, Vec<String>>,
) -> ReceiverCompletionTuple {
    let ty = match receiver {
        Type::Reference { inner, .. } => inner.as_ref(),
        ty => ty,
    };
    let mut deref_chain = Vec::new();
    let mut cursor = ty.clone();
    let mut visited = std::collections::HashSet::new();
    for _ in 0..32 {
        if !visited.insert(cursor.to_string()) {
            break;
        }
        deref_chain.push(cursor.clone());
        let Some(next) = declaration_types.deref_step(&cursor) else {
            break;
        };
        cursor = next;
    }
    let mut inherent = Vec::new();
    let mut seen_inherent = std::collections::HashSet::new();
    for candidate_ty in &deref_chain {
        for (name, signature) in declaration_types.source_inherent_completions(candidate_ty) {
            if seen_inherent.insert(name.clone()) {
                inherent.push((name, signature));
            }
        }
        if !unsatisfied_builtin_members.contains_key(candidate_ty)
            && let Some(owner) = crate::standard_library::builtin_owner_name(candidate_ty)
            && let Some(declaration) = rils_builtins::builtin(owner)
        {
            let mut blocked = Vec::new();
            for member in declaration
                .members
                .iter()
                .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Method)
            {
                let unsatisfied = crate::standard_library::builtin_method_requirements(
                    candidate_ty,
                    member,
                    &Type::Unknown,
                    true,
                )
                .into_iter()
                .any(|(actual, required)| {
                    let actual = declaration_types.resolve_canonical(&actual);
                    actual.is_concrete_type()
                        && required.is_concrete_type()
                        && declaration_types.trait_obligation(&actual, &required)
                            != crate::semantic::TraitObligation::Satisfied
                });
                if unsatisfied {
                    blocked.push(member.name.to_owned());
                }
            }
            if !blocked.is_empty() {
                blocked.sort();
                blocked.dedup();
                unsatisfied_builtin_members.insert(candidate_ty.clone(), blocked);
            }
        }
    }
    let fields = declared_fields_for(declaration_types, receiver);
    let mut declared = Vec::new();
    declared.extend(declaration_types.source_member_signatures(receiver));
    for candidate_ty in &deref_chain {
        declared.extend(default_members(declaration_types, candidate_ty));
        if candidate_ty != receiver {
            declared.extend(declaration_types.source_member_signatures(candidate_ty));
        }
    }
    declared
        .sort_by(|left, right| (&left.1, left.0.to_string()).cmp(&(&right.1, right.0.to_string())));
    declared.dedup();
    let mut members = Vec::new();
    let mut seen_native_names = std::collections::HashSet::new();
    for (depth, candidate_ty) in deref_chain.iter().enumerate() {
        if !candidate_ty.is_concrete_type() {
            continue;
        }
        let is_declared = matches!(candidate_ty, Type::Named { name, .. } if declaration_types.is_declared_type(name));
        let mut layer_members = Vec::new();
        for declaration in rils_builtins::BUILTINS
            .iter()
            .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
        {
            if !declaration_types.implements_trait(candidate_ty, declaration.path) {
                continue;
            }
            for member in declaration.members.iter().filter(|member| {
                member.receiver.is_some()
                    && member.native_symbol.is_some()
                    && (!is_declared || (!member.required && member.native_bridge))
            }) {
                if seen_native_names.contains(member.name) {
                    continue;
                }
                if depth > 0 && member.receiver == Some(rils_builtins::ReceiverMode::Owned) {
                    continue;
                }
                if is_declared && declaration_types.has_inherent_method(candidate_ty, member.name) {
                    continue;
                }
                if depth == 0
                    && !crate::standard_library::builtin_member_receiver_available(receiver, member)
                {
                    continue;
                }
                if declaration.path == "Iterator"
                    && crate::standard_library::iterator_native_method_error(
                        declaration_types,
                        candidate_ty,
                        member.name,
                    )
                    .is_some()
                {
                    continue;
                }
                let candidates =
                    crate::standard_library::native_trait_method_candidates(member.name, |owner| {
                        declaration_types.implements_trait(candidate_ty, owner)
                    });
                if let [(owner, _)] = candidates.as_slice()
                    && declaration_types
                        .member_candidates(candidate_ty, member.name)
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
                    let required = declaration_types
                        .trait_instance(candidate_ty, &Type::named(owner))
                        .unwrap_or_else(|| {
                            declaration_types.resolve_canonical(&Type::named(owner))
                        });
                    if declaration_types
                        .builtin_impl_method_with_trait(candidate_ty, None, member.name)
                        .is_some_and(|(_, _, provided)| {
                            provided.is_some_and(|provided| {
                                declaration_types.resolve_canonical(&provided) == required
                            })
                        })
                    {
                        // The source template is the selected implementation
                        // of this exact trait, not another same-named method.
                        continue;
                    }
                    layer_members.push((owner.clone(), member.name.to_owned()));
                }
            }
        }
        for (_, name) in &layer_members {
            seen_native_names.insert(name.clone());
        }
        members.extend(layer_members);
    }
    members.sort();
    members.dedup();
    (inherent, fields, declared, members)
}

impl DocumentAnalysis {
    pub fn has_member_completions_for(&self, receiver: &Type) -> bool {
        self.native_trait_members.contains_key(receiver)
    }

    pub fn inherent_completions(&self, receiver: &Type) -> &[(String, String)] {
        self.inherent_completions
            .get(receiver)
            .map_or(&[], Vec::as_slice)
    }
    /// Named and positional fields at the receiver's instantiated type.
    pub fn declared_fields(&self, receiver: &Type) -> &[(String, Type)] {
        self.declared_fields
            .get(receiver)
            .map_or(&[], Vec::as_slice)
    }

    /// Applicable declared methods retain their selected trait and resolved signature.
    pub fn declared_trait_members(&self, receiver: &Type) -> &[(Type, String, Type)] {
        self.declared_trait_members
            .get(receiver)
            .map_or(&[], Vec::as_slice)
    }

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
        for receiver in types {
            if self.native_trait_members.contains_key(receiver) {
                continue;
            }
            let (inherent, fields, declared, members) = compute_receiver_completions(
                declaration_types,
                receiver,
                &mut self.unsatisfied_builtin_members,
            );
            if !inherent.is_empty() {
                self.inherent_completions.insert(receiver.clone(), inherent);
            }
            self.declared_fields.insert(receiver.clone(), fields);
            self.declared_trait_members
                .insert(receiver.clone(), declared);
            self.native_trait_members.insert(receiver.clone(), members);
        }
    }
}

fn default_members(
    declarations: &crate::semantic::DeclarationTypeResolver,
    receiver: &Type,
) -> Vec<(Type, String, Type)> {
    if !receiver.is_concrete_type() {
        return Vec::new();
    }
    let mut members = declarations.builtin_impl_members(receiver);
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
    {
        if !declarations.implements_trait(receiver, declaration.path) {
            continue;
        }
        for member in declaration.members.iter().filter(|member| {
            member.receiver.is_some() && !member.required && member.native_symbol.is_none()
        }) {
            if declarations.has_inherent_method(receiver, member.name)
                || crate::standard_library::builtin_member_for_type(receiver, member.name).is_some()
            {
                continue;
            }
            let candidates =
                crate::standard_library::builtin_trait_default_candidates(member.name, |owner| {
                    declarations.implements_trait(receiver, owner)
                });
            let [(owner, _)] = candidates.as_slice() else {
                continue;
            };
            if !crate::standard_library::native_trait_method_candidates(member.name, |owner| {
                declarations.implements_trait(receiver, owner)
            })
            .is_empty()
                || declarations
                    .member_candidates(receiver, member.name)
                    .is_some_and(|available| {
                        available
                            .iter()
                            .filter(|(_, result)| {
                                *result == crate::semantic::TraitObligation::Satisfied
                            })
                            .count()
                            != 1
                    })
            {
                continue;
            }
            let required = Type::named(*owner);
            let Some(signature) = declarations.trait_member_type(&required, receiver, member.name)
            else {
                continue;
            };
            let required = declarations
                .trait_instance(receiver, &required)
                .unwrap_or(required);
            members.push((
                required,
                member.name.to_owned(),
                declarations.resolve_canonical(&signature),
            ));
        }
    }
    members
        .sort_by(|left, right| (&left.1, left.0.to_string()).cmp(&(&right.1, right.0.to_string())));
    members.dedup();
    members
}
