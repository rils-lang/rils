//! Source member eligibility shares the trait obligation solver.
use super::*;

impl DeclarationTypeResolver {
    /// Instantiated source trait signatures for editor discovery.
    pub fn source_member_signatures(&self, receiver: &Type) -> Vec<(Type, String, Type)> {
        let mut names = HashSet::new();
        if let Some(index) = self.impl_index() {
            let canonical_receiver = self.resolve_canonical(receiver);
            let mut receiver_keys = HashSet::new();
            let mut wildcard_receiver = false;
            let mut current = &canonical_receiver;
            loop {
                if let Some(key) = self.target_head_key(current) {
                    receiver_keys.insert(key);
                } else {
                    wildcard_receiver = true;
                    break;
                }
                if let Type::Reference { inner, .. } = current {
                    current = inner;
                } else {
                    break;
                }
            }
            for &idx in &index.source_impls {
                if !wildcard_receiver {
                    let impl_key = self.target_head_key(&index.headers[idx].target);
                    if let Some(ref key) = impl_key
                        && !receiver_keys.contains(key)
                    {
                        continue;
                    }
                }
                for name in &self.implementations[idx].methods {
                    names.insert(name);
                }
            }
        } else {
            for declaration in &self.implementations {
                if declaration.builtin_id.is_none() {
                    for name in &declaration.methods {
                        names.insert(name);
                    }
                }
            }
        }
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
        let index = self.impl_index();
        while let Type::Reference { mutable, inner } = target {
            if !*mutable
                && member == "clone"
                && matches!(inner.as_ref(), Type::Str | Type::Slice(_))
            {
                break;
            }
            let has_explicit_ref_impl = if let Some(index) = &index {
                index.by_method.get(member).is_some_and(|indices| {
                    indices.iter().any(|&idx| {
                        self.match_implementation_with_header(
                            &self.implementations[idx],
                            &index.headers[idx],
                            target,
                            None,
                        )
                        .is_some()
                    })
                })
            } else {
                self.implementations.iter().any(|declaration| {
                    declaration.methods.iter().any(|name| name == member)
                        && self
                            .match_implementation(declaration, target, None)
                            .is_some()
                })
            };
            if has_explicit_ref_impl {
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
        self.member_call_candidates_with_result(target, member, arguments, None)
    }

    pub fn member_call_candidates_with_result(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Vec<(Type, Type)> {
        if self.has_field(target, member) || self.has_inherent_method(target, member) {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        let index = self.impl_index();
        let mut visit_impl =
            |declaration: &obligations::ImplementationDeclaration,
             header: Option<&cache::ResolvedImplHeader>| {
                let Some(mut bindings) = (match header {
                    Some(header) => {
                        self.match_implementation_with_header(declaration, header, target, None)
                    }
                    None => self.match_implementation(declaration, target, None),
                }) else {
                    return;
                };
                // Give unbound impl parameters a separate namespace before inserting
                // caller types; a caller's T must never become an inference variable.
                let mut pending = Vec::new();
                let mut matcher_params = Vec::new();
                for parameter in &declaration.parameters {
                    if !bindings.contains_key(&parameter.name) {
                        let fresh = format!("#member-impl:{}", parameter.name);
                        bindings.insert(parameter.name.clone(), Type::Variable(fresh.clone()));
                        pending.push(fresh.clone());
                        let mut renamed = parameter.clone();
                        renamed.name = fresh;
                        matcher_params.push(renamed);
                    }
                }
                let required = match header {
                    Some(header) => header.trait_type.substitute(&bindings),
                    None => self
                        .resolve(&declaration.trait_type, &declaration.module)
                        .substitute(&bindings),
                };
                let required = self.trait_instance(target, &required).unwrap_or(required);
                let method_params = declaration
                    .method_parameters
                    .get(member)
                    .cloned()
                    .or_else(|| self.trait_method_parameters(&required, member))
                    .unwrap_or_default();
                let mut method_renames = HashMap::new();
                for parameter in &method_params {
                    let fresh = format!("#member-method:{}", parameter.name);
                    method_renames.insert(parameter.name.clone(), Type::Variable(fresh.clone()));
                    let mut renamed = parameter.clone();
                    renamed.name = fresh;
                    matcher_params.push(renamed);
                }
                let Some(Type::Function {
                    mut parameters,
                    return_type,
                }) = self.instantiated_trait_member(&required, target, member, &method_renames)
                else {
                    return;
                };
                let Some(parameters) = parameters.as_mut() else {
                    return;
                };
                let Type::Named { name, .. } = &required else {
                    return;
                };
                if !self.is_declared_type(name) {
                    let Some(mode) = crate::standard_library::builtin_trait_name(name)
                        .and_then(|owner| rils_builtins::builtin_member(owner, member))
                        .and_then(|method| method.receiver)
                    else {
                        return;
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
                    return;
                }
                let mut matcher = super::impl_matching::ImplMatcher::new(&matcher_params);
                if !parameters
                    .iter()
                    .skip(1)
                    .zip(arguments)
                    .all(|(expected, actual)| matcher.argument_matches(expected, actual))
                {
                    return;
                }
                if let Some(expected_result) = result
                    && !match_return_type(&mut matcher, &return_type, expected_result)
                {
                    return;
                }
                if !self.constrain_method_bounds(
                    &method_params,
                    &declaration.module,
                    &bindings,
                    &method_renames,
                    &mut matcher,
                ) {
                    return;
                }
                if pending
                    .iter()
                    .any(|name| !matcher.bindings.contains_key(name))
                {
                    return;
                }
                let required = self.resolve_canonical(&required.substitute(&matcher.bindings));
                if self.trait_obligation(target, &required) != TraitObligation::Satisfied {
                    return;
                }
                if !self.check_method_bounds(
                    &method_params,
                    &declaration.module,
                    &bindings,
                    &method_renames,
                    &matcher.bindings,
                ) {
                    return;
                }
                let signature = self.resolve_canonical(
                    &Type::function(parameters.clone(), *return_type).substitute(&matcher.bindings),
                );
                candidates.push((required, signature));
            };
        if let Some(index) = &index {
            if let Some(indices) = index.by_method.get(member) {
                for &idx in indices {
                    visit_impl(&self.implementations[idx], Some(&index.headers[idx]));
                }
            }
        } else {
            for declaration in &self.implementations {
                if declaration.methods.iter().any(|name| name == member) {
                    visit_impl(declaration, None);
                }
            }
        }
        for (required, result_status) in self.member_candidates(target, member).unwrap_or_default()
        {
            if result_status != TraitObligation::Satisfied
                || !matches!(&required, Type::Named { name, .. } if !self.is_declared_type(name))
                || self
                    .source_trait_method(target, &required, member)
                    .is_some()
                || self
                    .builtin_impl_method(target, Some(&required), member)
                    .is_some()
                || candidates.iter().any(|(existing, _)| existing == &required)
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

    /// Resolve receiverless trait associated functions on a concrete or partially
    /// inferred owner type (such as `Vec::from`, `string::from`, `Vec::from_iter`,
    /// `i64::from`, `i16::try_from`, or user `MyType::from`).
    /// Returns `(resolved_target, resolved_trait, signature)`.
    pub fn associated_trait_call_candidates(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Vec<(Type, Type, Type)> {
        let canonical_target = self.resolve_canonical(target);
        let target = &canonical_target;
        if self.has_inherent_method(target, member) {
            return Vec::new();
        }
        let is_integer_try_from = matches!(target, Type::Integer(_)) && member == "try_from";
        if !is_integer_try_from
            && !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && crate::standard_library::builtin_member_for_type(target, member)
                .is_some_and(|method| method.receiver.is_none() && method.trait_name.is_none())
        {
            return Vec::new();
        }
        let mut candidates = Vec::new();
        if member == "from"
            && arguments.len() == 1
            && matches!(target, Type::Integer(_) | Type::Float(_))
            && rils_builtins::numeric_from_supported(target, &arguments[0])
        {
            let source = arguments[0].clone();
            candidates.push((
                target.clone(),
                Type::Named {
                    name: "core::convert::From".into(),
                    arguments: vec![source.clone()],
                },
                Type::function(vec![source], target.clone()),
            ));
        }
        if is_integer_try_from
            && arguments.len() == 1
            && let Some(err_name) = rils_builtins::numeric_try_from_error(target, &arguments[0])
        {
            let source = arguments[0].clone();
            let err_ty = Type::named(err_name);
            candidates.push((
                target.clone(),
                Type::Named {
                    name: "core::convert::TryFrom".into(),
                    arguments: vec![source.clone()],
                },
                Type::function(
                    vec![source],
                    Type::Result(Box::new(target.clone()), Box::new(err_ty)),
                ),
            ));
        }
        let mut owner_placeholders = Vec::new();
        collect_owner_placeholders(target, &mut owner_placeholders);
        if owner_placeholders.is_empty()
            && !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && let Some(owner) = crate::standard_library::builtin_owner_name(target)
            && let Some(decl) = rils_builtins::builtin(owner)
        {
            for builtin_member in decl
                .members
                .iter()
                .filter(|m| m.name == member && m.receiver.is_none() && m.trait_name.is_some())
            {
                let trait_name = builtin_member.trait_name.expect("trait_name checked");
                if let Some(Type::Function {
                    parameters: Some(params),
                    return_type,
                }) =
                    crate::standard_library::builtin_trait_member_type(trait_name, target, member)
                {
                    let params: Vec<Type> = params
                        .into_iter()
                        .map(|p| self.resolve_canonical(&p))
                        .collect();
                    let ret = self.resolve_canonical(&return_type);
                    if params.len() == arguments.len()
                        && params.iter().zip(arguments).all(|(expected, actual)| {
                            let mut matcher = super::impl_matching::ImplMatcher::new(&[]);
                            matcher.argument_matches(expected, actual)
                        })
                        && result.is_none_or(|expected| {
                            let mut matcher = super::impl_matching::ImplMatcher::new(&[]);
                            match_return_type(&mut matcher, &ret, expected)
                        })
                    {
                        let trait_path = rils_builtins::native_definitions::TRAIT_EXPORTS
                            .iter()
                            .find_map(|&(module, name)| {
                                (name == trait_name).then(|| format!("{module}::{name}"))
                            })
                            .unwrap_or_else(|| trait_name.to_owned());
                        candidates.push((
                            target.clone(),
                            Type::named(trait_path),
                            Type::function(params, ret),
                        ));
                    }
                }
            }
        }
        let index = self.impl_index();
        let mut visit_assoc =
            |declaration: &obligations::ImplementationDeclaration,
             header: Option<&cache::ResolvedImplHeader>| {
                let declared_trait_buf;
                let declared_trait_raw = match header {
                    Some(header) => &header.trait_type,
                    None => {
                        declared_trait_buf =
                            self.resolve(&declaration.trait_type, &declaration.module);
                        &declared_trait_buf
                    }
                };
                if self
                    .trait_receiver_mode(declared_trait_raw, member)
                    .is_some()
                {
                    return;
                }
                let mut impl_renames = HashMap::new();
                let mut impl_param_names = Vec::new();
                let mut matcher_params = Vec::new();
                for parameter in &declaration.parameters {
                    let fresh = format!("#assoc-impl:{}", parameter.name);
                    impl_renames.insert(parameter.name.clone(), Type::Variable(fresh.clone()));
                    impl_param_names.push(fresh.clone());
                    let mut renamed = parameter.clone();
                    renamed.name = fresh;
                    matcher_params.push(renamed);
                }
                for placeholder in &owner_placeholders {
                    matcher_params.push(crate::ast::GenericParameter {
                        is_const: false,
                        name: placeholder.clone(),
                        bounds: Vec::new(),
                        default: None,
                        span: crate::Span::default(),
                    });
                }
                let pattern_target = match header {
                    Some(header) => header.target.substitute(&impl_renames),
                    None => self
                        .resolve(&declaration.target, &declaration.module)
                        .substitute(&impl_renames),
                };
                let mut target_bindings = HashMap::new();
                if !unify_owner_and_pattern(
                    &pattern_target,
                    target,
                    &impl_param_names,
                    &owner_placeholders,
                    &mut target_bindings,
                ) {
                    return;
                }
                let matched_target = target.substitute(&target_bindings);
                let substituted_impl_renames: HashMap<String, Type> = impl_renames
                    .iter()
                    .map(|(k, v)| (k.clone(), v.substitute(&target_bindings)))
                    .collect();
                let required = declared_trait_raw.substitute(&substituted_impl_renames);
                let required = self
                    .trait_instance(&matched_target, &required)
                    .unwrap_or(required);
                let method_params = declaration
                    .method_parameters
                    .get(member)
                    .cloned()
                    .or_else(|| self.trait_method_parameters(&required, member))
                    .unwrap_or_default();
                let mut method_renames = HashMap::new();
                for parameter in &method_params {
                    let fresh = format!("#assoc-method:{}", parameter.name);
                    method_renames.insert(parameter.name.clone(), Type::Variable(fresh.clone()));
                    let mut renamed = parameter.clone();
                    renamed.name = fresh;
                    matcher_params.push(renamed);
                }
                let Some(Type::Function {
                    parameters: Some(parameters),
                    return_type,
                }) = self.instantiated_trait_member(
                    &required,
                    &matched_target,
                    member,
                    &method_renames,
                )
                else {
                    return;
                };
                if parameters.len() != arguments.len() {
                    return;
                }
                let mut matcher = super::impl_matching::ImplMatcher::new(&matcher_params);
                if let Some(expected_result) = result
                    && !match_return_type(&mut matcher, &return_type, expected_result)
                {
                    return;
                }
                if !parameters.iter().zip(arguments).all(|(expected, actual)| {
                    let expected = expected.substitute(&matcher.bindings);
                    if let (
                        Type::ArrayParameter { element, length },
                        Type::Array {
                            element: actual_elem,
                            length: 0,
                        },
                    ) = (&expected, actual)
                        && matches!(actual_elem.as_ref(), Type::Unknown)
                        && element.is_concrete_type()
                    {
                        return matcher.matches(
                            &Type::ArrayParameter {
                                element: element.clone(),
                                length: length.clone(),
                            },
                            &Type::Array {
                                element: element.clone(),
                                length: 0,
                            },
                        );
                    }
                    matcher.argument_matches(&expected, actual)
                }) {
                    return;
                }
                if !self.constrain_method_bounds(
                    &method_params,
                    &declaration.module,
                    &substituted_impl_renames,
                    &method_renames,
                    &mut matcher,
                ) {
                    return;
                }
                let resolved_target =
                    self.resolve_canonical(&matched_target.substitute(&matcher.bindings));
                let resolved_trait =
                    self.resolve_canonical(&required.substitute(&matcher.bindings));
                if has_internal_placeholder(&resolved_target)
                    || has_internal_placeholder(&resolved_trait)
                {
                    return;
                }
                if self.trait_obligation(&resolved_target, &resolved_trait)
                    != TraitObligation::Satisfied
                {
                    return;
                }
                if !self.check_method_bounds(
                    &method_params,
                    &declaration.module,
                    &substituted_impl_renames,
                    &method_renames,
                    &matcher.bindings,
                ) {
                    return;
                }
                let signature = self.resolve_canonical(
                    &Type::function(parameters, *return_type).substitute(&matcher.bindings),
                );
                if has_internal_placeholder(&signature) {
                    return;
                }
                candidates.push((resolved_target, resolved_trait, signature));
            };
        if let Some(index) = &index {
            if let Some(indices) = index.by_method.get(member) {
                for &idx in indices {
                    visit_assoc(&self.implementations[idx], Some(&index.headers[idx]));
                }
            }
        } else {
            for declaration in &self.implementations {
                if declaration.methods.iter().any(|name| name == member) {
                    visit_assoc(declaration, None);
                }
            }
        }
        candidates.sort_by_key(|(target, required, _)| format!("{target}:{required}"));
        candidates.dedup();
        candidates
    }

    pub(crate) fn trait_method_parameters(
        &self,
        required: &Type,
        member: &str,
    ) -> Option<Vec<crate::ast::GenericParameter>> {
        let name = match required {
            Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => name.as_str(),
            _ => return None,
        };
        self.traits
            .get(name)
            .or_else(|| super::traits::builtin_trait_contract(name))?
            .methods
            .iter()
            .find(|method| method.name == member)
            .map(|method| method.generic_parameters.clone())
    }

    fn constrain_method_bounds(
        &self,
        method_params: &[crate::ast::GenericParameter],
        module: &[String],
        impl_bindings: &HashMap<String, Type>,
        method_renames: &HashMap<String, Type>,
        matcher: &mut super::impl_matching::ImplMatcher<'_>,
    ) -> bool {
        let mut combined = impl_bindings.clone();
        combined.extend(method_renames.clone());
        for parameter in method_params {
            let Some(Type::Variable(renamed)) = method_renames.get(&parameter.name) else {
                continue;
            };
            let Some(actual) = matcher.bindings.get(renamed).cloned() else {
                continue;
            };
            for bound in &parameter.bounds {
                let resolved_bound = self
                    .resolve(bound, module)
                    .substitute(&combined)
                    .substitute(&matcher.bindings);
                let Type::ConstrainedTrait {
                    name,
                    arguments,
                    bindings,
                } = resolved_bound
                else {
                    continue;
                };
                for (assoc_name, expected_assoc) in bindings {
                    let projected = self.resolve_canonical(&Type::Associated {
                        base: Box::new(actual.clone()),
                        trait_name: Some(name.clone()),
                        trait_arguments: arguments.clone(),
                        name: assoc_name,
                        arguments: Vec::new(),
                    });
                    if matches!(projected, Type::Associated { .. }) {
                        return false;
                    }
                    let expected_assoc = expected_assoc.substitute(&matcher.bindings);
                    if !matcher.matches(&expected_assoc, &projected) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn check_method_bounds(
        &self,
        method_params: &[crate::ast::GenericParameter],
        module: &[String],
        impl_bindings: &HashMap<String, Type>,
        method_renames: &HashMap<String, Type>,
        matcher_bindings: &HashMap<String, Type>,
    ) -> bool {
        let mut combined = impl_bindings.clone();
        combined.extend(method_renames.clone());
        for parameter in method_params {
            let Some(Type::Variable(renamed)) = method_renames.get(&parameter.name) else {
                continue;
            };
            let Some(actual) = matcher_bindings.get(renamed) else {
                continue;
            };
            if !actual.is_type_witness() {
                continue;
            }
            for bound in &parameter.bounds {
                let required = self.resolve_canonical(
                    &self
                        .resolve(bound, module)
                        .substitute(&combined)
                        .substitute(matcher_bindings),
                );
                if self.trait_obligation(actual, &required) != TraitObligation::Satisfied {
                    return false;
                }
            }
        }
        true
    }

    pub fn has_field(&self, target: &Type, field: &str) -> bool {
        let target = self.peel_deref_for_field(target, field);
        matches!(target, Type::Named { ref name, .. } if self.fields.get(name).is_some_and(|fields| fields.members.contains_key(field)))
    }

    pub(crate) fn resolved_record_field(
        &self,
        target: &Type,
        field: &str,
    ) -> Option<crate::semantic::ResolvedField> {
        use crate::semantic::{NominalOwner, ResolvedField};
        let target = self.peel_deref_for_field(target, field);
        let Type::Named { name, .. } = &target else {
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
        let member = crate::standard_library::builtin_member_for_type(&target, field)?;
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
        if let Some(index) = self.impl_index() {
            return index.inherent_by_method.get(member).is_some_and(|indices| {
                indices.iter().any(|&idx| {
                    self.inherent_methods[idx]
                        .matching_method_with_resolved(
                            self,
                            &index.inherent_targets[idx],
                            target,
                            member,
                        )
                        .is_some()
                })
            });
        }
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
        if self.has_inherent_method(target, member)
            || self.builtin_inherent_impl_match(target, member).is_some()
        {
            return None;
        }
        if !matches!(target, Type::Named { name, .. } if self.is_declared_type(name))
            && crate::standard_library::builtin_member_for_type(target, member)
                .is_some_and(|method| method.receiver.is_some() && method.trait_name.is_none())
        {
            return None;
        }
        let mut candidates = Vec::new();
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.by_method.get(member) {
                for &idx in indices {
                    let declaration = &self.implementations[idx];
                    let header = &index.headers[idx];
                    let Some(bindings) =
                        self.match_implementation_with_header(declaration, header, target, None)
                    else {
                        continue;
                    };
                    let required = header.trait_type.substitute(&bindings);
                    let result = self.trait_obligation(target, &required);
                    candidates.push((required, result));
                }
            }
        } else {
            for declaration in &self.implementations {
                if !declaration.methods.iter().any(|name| name == member) {
                    continue;
                }
                let Some(bindings) = self.match_implementation(declaration, target, None) else {
                    continue;
                };
                let required = self
                    .resolve(&declaration.trait_type, &declaration.module)
                    .substitute(&bindings);
                let result = self.trait_obligation(target, &required);
                candidates.push((required, result));
            }
        }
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
        let is_declared = matches!(target, Type::Named { name, .. } if self.is_declared_type(name));
        if crate::standard_library::builtin_member_for_type(target, member).is_none() {
            for (owner, decl) in
                crate::standard_library::native_trait_method_candidates(member, |owner| {
                    self.implements_trait(target, owner)
                        || (!is_declared
                            && (rils_builtins::structural_trait_requirements(
                                target,
                                &Type::named(owner),
                            )
                            .is_some()
                                || crate::standard_library::builtin_trait_name(owner).is_some_and(
                                    |name| {
                                        crate::standard_library::builtin_implements_with(
                                            target,
                                            name,
                                            |_, _| true,
                                        )
                                    },
                                )))
                })
            {
                if is_declared && (decl.required || !decl.native_bridge) {
                    continue;
                }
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

fn match_return_type(
    matcher: &mut super::impl_matching::ImplMatcher<'_>,
    pattern: &Type,
    actual: &Type,
) -> bool {
    if matches!(actual, Type::Unknown) {
        return true;
    }
    if let (Type::Result(ok_pat, err_pat), Type::Result(ok_act, err_act)) = (pattern, actual) {
        if !matches!(ok_act.as_ref(), Type::Unknown) && !matcher.matches(ok_pat, ok_act) {
            return false;
        }
        if matches!(err_pat.as_ref(), Type::Associated { .. })
            || matches!(err_act.as_ref(), Type::Unknown)
        {
            return true;
        }
        return matcher.matches(err_pat, err_act);
    }
    matcher.matches(pattern, actual)
}

fn collect_owner_placeholders(ty: &Type, out: &mut Vec<String>) {
    match ty {
        Type::Variable(name) if name.starts_with("#owner:") || name.starts_with("#alias:") => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        Type::Named { arguments, .. } | Type::Tuple(arguments) => {
            for arg in arguments {
                collect_owner_placeholders(arg, out);
            }
        }
        Type::Option(inner)
        | Type::Slice(inner)
        | Type::Reference { inner, .. }
        | Type::Array { element: inner, .. }
        | Type::ArrayParameter { element: inner, .. } => collect_owner_placeholders(inner, out),
        Type::Result(ok, err) => {
            collect_owner_placeholders(ok, out);
            collect_owner_placeholders(err, out);
        }
        _ => {}
    }
}

fn has_internal_placeholder(ty: &Type) -> bool {
    match ty {
        Type::Variable(name) => {
            name.starts_with("#owner:")
                || name.starts_with("#alias:")
                || name.starts_with("#assoc-impl:")
                || name.starts_with("#assoc-method:")
                || name.starts_with("#member-impl:")
                || name.starts_with("#member-method:")
        }
        Type::Named { arguments, .. } | Type::Tuple(arguments) => {
            arguments.iter().any(has_internal_placeholder)
        }
        Type::ConstrainedTrait {
            arguments,
            bindings,
            ..
        } => {
            arguments.iter().any(has_internal_placeholder)
                || bindings.iter().any(|(_, ty)| has_internal_placeholder(ty))
        }
        Type::Option(inner)
        | Type::Slice(inner)
        | Type::Reference { inner, .. }
        | Type::Array { element: inner, .. }
        | Type::ArrayParameter { element: inner, .. } => has_internal_placeholder(inner),
        Type::Result(ok, err) => has_internal_placeholder(ok) || has_internal_placeholder(err),
        Type::Function {
            parameters,
            return_type,
        } => {
            parameters
                .as_ref()
                .is_some_and(|params| params.iter().any(has_internal_placeholder))
                || has_internal_placeholder(return_type)
        }
        Type::Associated {
            base,
            trait_arguments,
            arguments,
            ..
        } => {
            has_internal_placeholder(base)
                || trait_arguments.iter().any(has_internal_placeholder)
                || arguments.iter().any(has_internal_placeholder)
        }
        _ => false,
    }
}

fn unify_owner_and_pattern(
    pattern: &Type,
    target: &Type,
    impl_vars: &[String],
    owner_vars: &[String],
    bindings: &mut HashMap<String, Type>,
) -> bool {
    let pattern = pattern.substitute(bindings);
    let target = target.substitute(bindings);
    match (&pattern, &target) {
        (Type::Variable(name), other) if impl_vars.contains(name) => {
            if let Some(existing) = bindings.get(name) {
                super::bound_identity::same(existing, other)
            } else {
                bindings.insert(name.clone(), other.clone());
                true
            }
        }
        (other, Type::Variable(name)) if owner_vars.contains(name) => {
            if let Some(existing) = bindings.get(name) {
                super::bound_identity::same(existing, other)
            } else {
                bindings.insert(name.clone(), other.clone());
                true
            }
        }
        (
            Type::Named {
                name: a,
                arguments: aa,
            },
            Type::Named {
                name: b,
                arguments: ba,
            },
        ) => {
            a == b
                && aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba)
                    .all(|(x, y)| unify_owner_and_pattern(x, y, impl_vars, owner_vars, bindings))
        }
        (Type::Option(a), Type::Option(b)) | (Type::Slice(a), Type::Slice(b)) => {
            unify_owner_and_pattern(a, b, impl_vars, owner_vars, bindings)
        }
        (Type::Result(ao, ae), Type::Result(bo, be)) => {
            unify_owner_and_pattern(ao, bo, impl_vars, owner_vars, bindings)
                && unify_owner_and_pattern(ae, be, impl_vars, owner_vars, bindings)
        }
        (Type::Tuple(a), Type::Tuple(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| unify_owner_and_pattern(x, y, impl_vars, owner_vars, bindings))
        }
        (
            Type::Array {
                element: a,
                length: al,
            },
            Type::Array {
                element: b,
                length: bl,
            },
        ) => al == bl && unify_owner_and_pattern(a, b, impl_vars, owner_vars, bindings),
        (
            Type::Reference {
                mutable: am,
                inner: a,
            },
            Type::Reference {
                mutable: bm,
                inner: b,
            },
        ) => am == bm && unify_owner_and_pattern(a, b, impl_vars, owner_vars, bindings),
        _ => super::bound_identity::same(&pattern, &target),
    }
}
