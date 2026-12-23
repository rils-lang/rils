//! Standard-library templates enter the ordinary implementation query.
use std::sync::OnceLock;

use super::*;

fn builtin_impl_declarations() -> &'static [obligations::ImplementationDeclaration] {
    static DECLARATIONS: OnceLock<Vec<obligations::ImplementationDeclaration>> = OnceLock::new();
    DECLARATIONS.get_or_init(|| {
        crate::builtin_impls()
            .iter()
            .filter_map(|implementation| {
                let trait_type = implementation.trait_type.as_ref()?;
                let builtin_trait_key = match trait_type {
                    Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => {
                        crate::standard_library::builtin_trait_name(name)
                    }
                    _ => None,
                };
                let builtin_target_key = match &implementation.target {
                    Type::Integer(integer) => Some(integer.name()),
                    Type::Float(float) => Some(float.name()),
                    Type::String => Some("string"),
                    Type::Option(_) => Some("Option"),
                    Type::Result(_, _) => Some("Result"),
                    Type::Named { name, .. } => crate::standard_library::builtin_type_name(name),
                    _ => None,
                };
                Some(obligations::ImplementationDeclaration {
                    builtin_id: Some(implementation.id),
                    builtin_trait_key,
                    builtin_target_key,
                    method_locations: HashMap::new(),
                    method_parameters: implementation
                        .methods
                        .iter()
                        .map(|method| (method.name.clone(), method.generic_parameters.clone()))
                        .collect(),
                    target: implementation.target.clone(),
                    trait_type: trait_type.clone(),
                    parameters: implementation.generic_parameters.clone(),
                    associated_types: implementation.associated_types.clone(),
                    methods: implementation
                        .methods
                        .iter()
                        .map(|method| method.name.clone())
                        .collect(),
                    field_traits: Vec::new(),
                    derive_origin: None,
                    module: implementation.module.clone(),
                })
            })
            .collect()
    })
}

impl Default for DeclarationTypeResolver {
    fn default() -> Self {
        Self {
            identities: crate::database::DeclarationIdentities::default(),
            exports: Default::default(),
            copy_types: Default::default(),
            inline_layouts: Default::default(),
            types: Default::default(),
            type_parameters: Default::default(),
            exposed_types: Default::default(),
            aliases: Default::default(),
            imports: Default::default(),
            globs: Default::default(),
            private_paths: Default::default(),
            file_modules: Default::default(),
            data: Default::default(),
            module_lets: Default::default(),
            functions: Default::default(),
            function_definitions: Default::default(),
            traits: Default::default(),
            inherent_methods: Default::default(),
            fields: Default::default(),
            source_variants: Default::default(),
            packages: Default::default(),
            host_types: Default::default(),
            host_flags: Default::default(),
            symbols: Default::default(),
            external_symbols: Default::default(),
            implementations: builtin_impl_declarations().to_vec(),
            caches: cache::new_shared_caches(),
        }
    }
}

impl DeclarationTypeResolver {
    /// Shared built-in-only resolver avoiding repeated clones of standard-library impls.
    pub(crate) fn builtin_default() -> &'static Self {
        static DEFAULT: OnceLock<DeclarationTypeResolver> = OnceLock::new();
        DEFAULT.get_or_init(DeclarationTypeResolver::default)
    }

    fn builtin_inherent_shape_match(
        &self,
        implementation: &'static crate::BuiltinImpl,
        target: &Type,
        member: &str,
    ) -> Option<(&'static crate::ast::ImplMethod, HashMap<String, Type>)> {
        if implementation.trait_type.is_some() {
            return None;
        }
        let method = implementation
            .methods
            .iter()
            .find(|method| method.name == member)?;
        let resolved_target = self.resolve(&implementation.target, &implementation.module);
        let mut matcher = impl_matching::ImplMatcher::new(&implementation.generic_parameters);
        if !matcher.matches(&resolved_target, target) {
            return None;
        }
        if implementation
            .generic_parameters
            .iter()
            .any(|p| !p.bounds.is_empty() && !matcher.bindings.contains_key(&p.name))
        {
            return None;
        }
        Some((method, matcher.bindings))
    }

    fn builtin_inherent_impls_for_method(member: &str) -> &'static [&'static crate::BuiltinImpl] {
        static BY_METHOD: OnceLock<HashMap<&'static str, Vec<&'static crate::BuiltinImpl>>> =
            OnceLock::new();
        let index = BY_METHOD.get_or_init(|| {
            let mut map: HashMap<&'static str, Vec<&'static crate::BuiltinImpl>> = HashMap::new();
            for implementation in crate::builtin_impls() {
                if implementation.trait_type.is_some() {
                    continue;
                }
                for method in &implementation.methods {
                    map.entry(method.name.as_str())
                        .or_default()
                        .push(implementation);
                }
            }
            map
        });
        index.get(member).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn builtin_inherent_impl_match(
        &self,
        target: &Type,
        member: &str,
    ) -> Option<(
        &'static crate::BuiltinImpl,
        &'static crate::ast::ImplMethod,
        HashMap<String, Type>,
    )> {
        if matches!(
            target,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return None;
        }
        let candidates = Self::builtin_inherent_impls_for_method(member);
        if candidates.is_empty() {
            return None;
        }
        let target = self.resolve_canonical(target);
        let mut matches = candidates.iter().copied().filter_map(|implementation| {
            let (method, bindings) =
                self.builtin_inherent_shape_match(implementation, &target, member)?;
            let eligible = implementation.generic_parameters.iter().all(|parameter| {
                parameter.bounds.iter().all(|bound| {
                    let actual = &bindings[&parameter.name];
                    let required = self
                        .resolve(bound, &implementation.module)
                        .substitute(&bindings);
                    self.trait_obligation(actual, &required) == TraitObligation::Satisfied
                })
            });
            eligible.then_some((implementation, method, bindings))
        });
        let selected = matches.next()?;
        matches.next().is_none().then_some(selected)
    }

    pub(crate) fn builtin_inherent_missing_bounds(
        &self,
        target: &Type,
        member: &str,
    ) -> Vec<(Type, Type)> {
        if matches!(
            target,
            Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
        ) {
            return Vec::new();
        }
        let candidates_list = Self::builtin_inherent_impls_for_method(member);
        if candidates_list.is_empty() {
            return Vec::new();
        }
        if self.builtin_inherent_impl_match(target, member).is_some() {
            return Vec::new();
        }
        let target = self.resolve_canonical(target);
        let mut candidates = candidates_list
            .iter()
            .copied()
            .filter_map(|implementation| {
                let (_, bindings) =
                    self.builtin_inherent_shape_match(implementation, &target, member)?;
                Some((implementation, bindings))
            });
        let Some((implementation, bindings)) = candidates.next() else {
            return Vec::new();
        };
        if candidates.next().is_some() {
            return Vec::new();
        }
        let mut missing = Vec::new();
        for parameter in &implementation.generic_parameters {
            let Some(actual) = bindings.get(&parameter.name) else {
                continue;
            };
            if !actual.is_concrete_type()
                && !matches!(actual, Type::BoundVariable { name, .. } if !name.starts_with('@'))
            {
                continue;
            }
            for bound in &parameter.bounds {
                let required = self
                    .resolve(bound, &implementation.module)
                    .substitute(&bindings);
                if self.trait_obligation(actual, &required) != TraitObligation::Satisfied {
                    missing.push((actual.clone(), required));
                }
            }
        }
        missing
    }

    fn builtin_inherent_impls_for_owner(owner: &str) -> &'static [&'static crate::BuiltinImpl] {
        static BY_OWNER: OnceLock<HashMap<&'static str, Vec<&'static crate::BuiltinImpl>>> =
            OnceLock::new();
        let index = BY_OWNER.get_or_init(|| {
            let mut map: HashMap<&'static str, Vec<&'static crate::BuiltinImpl>> = HashMap::new();
            let default = DeclarationTypeResolver::builtin_default();
            for implementation in crate::builtin_impls() {
                if implementation.trait_type.is_some() {
                    continue;
                }
                let resolved = default.resolve(&implementation.target, &implementation.module);
                if let Some(owner_head) = crate::standard_library::builtin_owner_name(&resolved) {
                    map.entry(owner_head).or_default().push(implementation);
                }
            }
            map
        });
        index.get(owner).map_or(&[], Vec::as_slice)
    }

    fn has_builtin_impl_method(member: &str) -> bool {
        static METHOD_NAMES: OnceLock<HashSet<&'static str>> = OnceLock::new();
        let names = METHOD_NAMES.get_or_init(|| {
            let mut set = HashSet::new();
            for implementation in crate::builtin_impls() {
                for method in &implementation.methods {
                    set.insert(method.name.as_str());
                }
            }
            set
        });
        names.contains(member)
    }

    pub(crate) fn builtin_inherent_template(
        &self,
        owner: &Type,
        member: &str,
    ) -> Option<(&'static crate::BuiltinImpl, &'static crate::ast::ImplMethod)> {
        let canonical = self.resolve_canonical(owner);
        if let Some((matched, method, _)) = self.builtin_inherent_impl_match(&canonical, member) {
            return Some((matched, method));
        }
        let owner_head = crate::standard_library::builtin_owner_name(&canonical)?;
        let matches: Vec<_> = Self::builtin_inherent_impls_for_owner(owner_head)
            .iter()
            .copied()
            .filter_map(|implementation| {
                let method = implementation
                    .methods
                    .iter()
                    .find(|method| method.name == member)?;
                Some((implementation, method))
            })
            .collect();
        match matches.as_slice() {
            [single] => Some(*single),
            // Disjoint `&T` / `&mut T` specializations (e.g. `copied`, `cloned`):
            // use the shared-reference template for bare UFCS inference; exact
            // mutability selection happens once concrete argument types are known.
            many if many.len() > 1 => many
                .iter()
                .find(|(imp, _)| {
                    matches!(
                        self.resolve(&imp.target, &imp.module),
                        Type::Option(inner) if matches!(inner.as_ref(), Type::Reference { mutable: false, .. })
                    ) || matches!(
                        self.resolve(&imp.target, &imp.module),
                        Type::Result(ok, _) if matches!(ok.as_ref(), Type::Reference { mutable: false, .. })
                    )
                })
                .copied(),
            _ => None,
        }
    }

    pub fn builtin_inherent_member_signature(
        &self,
        target: &Type,
        member: &str,
    ) -> Option<crate::types::FunctionSignature> {
        let canonical = self.resolve_canonical(target);
        let (matched, _, _) = self.builtin_inherent_impl_match(&canonical, member)?;
        let specialized = crate::builtin_impls::specialize_builtin_impl_signature(
            matched.id, &canonical, None, member,
        )?;
        let skip = usize::from(specialized.receiver_mode().is_some());
        let parameters = specialized
            .parameters
            .iter()
            .skip(skip)
            .map(|parameter| {
                self.resolve_canonical(parameter.type_annotation.as_ref().unwrap_or(&Type::Unknown))
            })
            .collect();
        let return_type =
            self.resolve_canonical(specialized.return_type.as_ref().unwrap_or(&Type::Unit));
        Some(crate::types::FunctionSignature::fixed(
            parameters,
            return_type,
        ))
    }

    pub(crate) fn builtin_inherent_completions(&self, target: &Type) -> Vec<(String, String)> {
        if target == &Type::Unknown {
            return Vec::new();
        }
        let target = self.resolve_canonical(target);
        let Some(owner_head) = crate::standard_library::builtin_owner_name(&target) else {
            return Vec::new();
        };
        let candidates = Self::builtin_inherent_impls_for_owner(owner_head);
        if candidates.is_empty() {
            return Vec::new();
        }
        let mut methods = std::collections::BTreeMap::new();
        for &implementation in candidates {
            let resolved_target = self.resolve(&implementation.target, &implementation.module);
            let mut matcher = impl_matching::ImplMatcher::new(&implementation.generic_parameters);
            if !matcher.matches(&resolved_target, &target) {
                continue;
            }
            if implementation
                .generic_parameters
                .iter()
                .any(|p| !p.bounds.is_empty() && !matcher.bindings.contains_key(&p.name))
            {
                continue;
            }
            let eligible = implementation.generic_parameters.iter().all(|parameter| {
                parameter.bounds.iter().all(|bound| {
                    let actual = &matcher.bindings[&parameter.name];
                    let required = self
                        .resolve(bound, &implementation.module)
                        .substitute(&matcher.bindings);
                    self.trait_obligation(actual, &required) == TraitObligation::Satisfied
                })
            });
            if !eligible {
                continue;
            }
            for method in &implementation.methods {
                if crate::builtin_impls::receiver_mode(method).is_none() {
                    continue;
                }
                if Self::builtin_inherent_impls_for_method(&method.name).len() > 1 {
                    let Some((matched, _, _)) =
                        self.builtin_inherent_impl_match(&target, &method.name)
                    else {
                        continue;
                    };
                    if matched.id != implementation.id {
                        continue;
                    }
                }
                let Some(specialized) = crate::builtin_impls::specialize_builtin_impl_signature(
                    implementation.id,
                    &target,
                    None,
                    &method.name,
                ) else {
                    continue;
                };
                let detail = self.display_text(&specialized.detail());
                methods.entry(method.name.clone()).or_insert_with(|| detail);
            }
        }
        methods.into_iter().collect()
    }

    pub fn builtin_inherent_path_completions(
        &self,
        owner: &Type,
    ) -> Vec<(String, String, &'static str)> {
        let canonical = self.resolve_canonical(owner);
        let Some(owner_head) = crate::standard_library::builtin_owner_name(&canonical) else {
            return Vec::new();
        };
        let has_concrete_args = match owner {
            Type::Option(inner) => inner.is_concrete_type(),
            Type::Result(ok, err) => ok.is_concrete_type() && err.is_concrete_type(),
            Type::Named { arguments, .. } => {
                !arguments.is_empty() && arguments.iter().all(Type::is_concrete_type)
            }
            _ => false,
        };
        let mut methods = std::collections::BTreeMap::new();
        for &implementation in Self::builtin_inherent_impls_for_owner(owner_head) {
            for method in &implementation.methods {
                if has_concrete_args {
                    let Some((matched, _, _)) =
                        self.builtin_inherent_impl_match(owner, &method.name)
                    else {
                        continue;
                    };
                    if matched.id != implementation.id {
                        continue;
                    }
                    let Some(specialized) = crate::builtin_impls::specialize_builtin_impl_signature(
                        implementation.id,
                        owner,
                        None,
                        &method.name,
                    ) else {
                        continue;
                    };
                    let detail = self.display_text(&specialized.detail());
                    methods
                        .entry(method.name.clone())
                        .or_insert_with(|| (detail, implementation.method_doc(&method.name)));
                } else {
                    let detail = self.display_text(&crate::analysis::impl_method_detail(method));
                    methods
                        .entry(method.name.clone())
                        .or_insert_with(|| (detail, implementation.method_doc(&method.name)));
                }
            }
        }
        methods
            .into_iter()
            .map(|(name, (detail, doc))| (name, detail, doc))
            .collect()
    }

    pub fn builtin_impl_members(&self, target: &Type) -> Vec<(Type, String, Type)> {
        static RECEIVER_METHODS: OnceLock<Vec<&'static str>> = OnceLock::new();
        let receiver_methods = RECEIVER_METHODS.get_or_init(|| {
            let mut names = Vec::new();
            for implementation in crate::builtin_impls() {
                if implementation.trait_type.is_none() {
                    continue;
                }
                for method in &implementation.methods {
                    if crate::builtin_impls::receiver_mode(method).is_some()
                        && !matches!(method.name.as_str(), "into" | "try_into")
                        && !names.contains(&method.name.as_str())
                    {
                        names.push(Box::leak(method.name.clone().into_boxed_str()));
                    }
                }
            }
            names
        });
        let mut members = Vec::new();
        for &method_name in receiver_methods {
            if let Some((id, Some(_), Some(required))) =
                self.builtin_impl_method_with_trait(target, None, method_name)
                && let Some(method) = crate::builtin_impls::specialize_builtin_impl_signature(
                    id,
                    target,
                    Some(&required),
                    method_name,
                )
            {
                let signature = Type::function(
                    method
                        .parameters
                        .iter()
                        .skip(1)
                        .map(|parameter| parameter.type_annotation.clone().unwrap_or(Type::Unknown))
                        .collect(),
                    method.return_type.unwrap_or(Type::Unit),
                );
                members.push((
                    self.resolve_canonical(&required),
                    method.name,
                    self.resolve_canonical(&signature),
                ));
            } else if method_name == "extend"
                && !self.has_field(target, "extend")
                && !self.has_inherent_method(target, "extend")
                && self
                    .member_candidates(target, "extend")
                    .is_some_and(|candidates| {
                        candidates
                            .iter()
                            .any(|(_, status)| *status == TraitObligation::Satisfied)
                    })
            {
                members.push((
                    Type::named("core::iter::Extend"),
                    "extend".into(),
                    Type::function(vec![Type::Variable("I".into())], Type::Unit),
                ));
            }
        }
        if !self.has_field(target, "into") && !self.has_inherent_method(target, "into") {
            members.push((
                Type::named("core::convert::Into"),
                "into".into(),
                Type::function(Vec::new(), Type::Variable("T".into())),
            ));
        }
        if !self.has_field(target, "try_into")
            && !self.has_inherent_method(target, "try_into")
            && (target.is_integer()
                || target.is_float()
                || self.implementations.iter().any(|declaration| {
                    declaration.builtin_id.is_none()
                        && declaration.builtin_trait_key == Some("TryFrom")
                }))
        {
            members.push((
                Type::named("core::convert::TryInto"),
                "try_into".into(),
                Type::function(
                    Vec::new(),
                    Type::Result(
                        Box::new(Type::Variable("T".into())),
                        Box::new(Type::Variable("Error".into())),
                    ),
                ),
            ));
        }
        members
    }

    pub fn builtin_impl_method(
        &self,
        target: &Type,
        required: Option<&Type>,
        member: &str,
    ) -> Option<(&'static str, Option<rils_builtins::ReceiverMode>)> {
        self.builtin_impl_method_with_trait(target, required, member)
            .map(|(id, receiver, _)| (id, receiver))
    }

    pub fn builtin_impl_method_with_trait(
        &self,
        target: &Type,
        required: Option<&Type>,
        member: &str,
    ) -> Option<(
        &'static str,
        Option<rils_builtins::ReceiverMode>,
        Option<Type>,
    )> {
        if !Self::has_builtin_impl_method(member) {
            return None;
        }
        let target = self.resolve_canonical(target);
        let required = required.map(|required| self.resolve_canonical(required));
        if required.is_none() {
            if self.has_field(&target, member) || self.has_inherent_method(&target, member) {
                return None;
            }
            if let Some((implementation, method, _)) =
                self.builtin_inherent_impl_match(&target, member)
            {
                return Some((
                    implementation.id,
                    crate::builtin_impls::receiver_mode(method),
                    None,
                ));
            }
            let candidates = self.member_candidates(&target, member)?;
            let applicable = candidates
                .iter()
                .filter(|(_, result)| *result == TraitObligation::Satisfied)
                .count();
            if applicable != 1 {
                return None;
            }
        }
        let mut selected = None;
        let mut visit = |declaration: &obligations::ImplementationDeclaration,
                         header: Option<&cache::ResolvedImplHeader>|
         -> bool {
            let Some(id) = declaration.builtin_id else {
                return true;
            };
            let Some(bindings) = (match header {
                Some(header) => self.implementation_bindings_with_header(
                    declaration,
                    header,
                    &target,
                    required.as_ref(),
                ),
                None => self.implementation_bindings(declaration, &target, required.as_ref()),
            }) else {
                return true;
            };
            let Some(method) =
                crate::builtin_impls::builtin_impl_by_id(id).and_then(|implementation| {
                    implementation.methods.iter().find(|m| m.name == member)
                })
            else {
                return true;
            };
            let provided = match header {
                Some(header) => header.trait_type.substitute(&bindings),
                None => self
                    .resolve(&declaration.trait_type, &declaration.module)
                    .substitute(&bindings),
            };
            let provided = self.trait_instance(&target, &provided).unwrap_or(provided);
            let candidate = (
                id,
                crate::builtin_impls::receiver_mode(method),
                Some(provided),
            );
            if selected.is_some() {
                return false;
            }
            selected = Some(candidate);
            true
        };
        if let Some(index) = self.impl_index() {
            if let Some(indices) = index.by_method.get(member) {
                for &idx in indices {
                    if !visit(&self.implementations[idx], Some(&index.headers[idx])) {
                        return None;
                    }
                }
            }
        } else {
            for declaration in &self.implementations {
                if declaration.methods.iter().any(|method| method == member)
                    && !visit(declaration, None)
                {
                    return None;
                }
            }
        }
        selected
    }
}
