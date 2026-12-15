//! One declaration-driven obligation query for analysis and both backends.
use super::*;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitObligation {
    Satisfied,
    Unsatisfied,
    Ambiguous,
    Recursive,
}

#[derive(Clone, Debug)]
pub(super) struct ImplementationDeclaration {
    pub builtin_id: Option<&'static str>,
    pub builtin_trait_key: Option<&'static str>,
    pub builtin_target_key: Option<&'static str>,
    pub target: Type,
    pub trait_type: Type,
    pub parameters: Vec<crate::ast::GenericParameter>,
    pub associated_types: Vec<crate::ast::AssociatedType>,
    pub methods: Vec<String>,
    pub method_locations: HashMap<String, (SourceMethodId, crate::Span)>,
    pub method_parameters: HashMap<String, Vec<crate::ast::GenericParameter>>,
    pub field_traits: Vec<Type>,
    pub derive_origin: Option<crate::Span>,
    pub module: Vec<String>,
}

type ObligationKey = (Type, Type);

/// A default/derived body can reuse a name span in several implementations.
/// Keep its owning implementation and trait, including synthetic declarations.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceMethodId {
    implementation: crate::Span,
    trait_name: String,
    member: String,
}

impl SourceMethodId {
    pub fn new(implementation: crate::Span, trait_name: &str, member: &str) -> Self {
        Self {
            implementation,
            trait_name: trait_name.into(),
            member: member.into(),
        }
    }
}

#[derive(Default)]
struct Query {
    active: HashSet<ObligationKey>,
    completed: HashMap<ObligationKey, TraitObligation>,
    hit_cycle: bool,
}

impl DeclarationTypeResolver {
    pub(crate) fn derived_source_origins(&self) -> HashSet<crate::Span> {
        if let Some(index) = self.impl_index() {
            return index
                .source_impls
                .iter()
                .filter_map(|&idx| self.implementations[idx].derive_origin)
                .collect();
        }
        self.implementations
            .iter()
            .filter_map(|declaration| declaration.derive_origin)
            .collect()
    }

    /// The selected source implementation's methods, identified by declarations
    /// rather than by the storage representation or constructor name of Self.
    pub fn source_trait_methods(
        &self,
        target: &Type,
        required: &Type,
    ) -> Option<HashMap<String, SourceMethodId>> {
        let declaration = self.source_trait_implementation(target, required)?;
        Some(
            declaration
                .method_locations
                .iter()
                .map(|(name, (id, _))| (name.clone(), id.clone()))
                .collect(),
        )
    }

    pub(super) fn source_trait_implementation(
        &self,
        target: &Type,
        required: &Type,
    ) -> Option<&ImplementationDeclaration> {
        let target = self.resolve_canonical(target);
        let required = self.trait_instance(&target, required)?;
        if let Some(index) = self.impl_index() {
            let mut found = None;
            let mut multiple = false;
            index.for_each_trait_candidate(self, &required, &target, |idx| {
                let declaration = &self.implementations[idx];
                if declaration.builtin_id.is_none()
                    && self
                        .implementation_bindings_with_header(
                            declaration,
                            &index.headers[idx],
                            &target,
                            Some(&required),
                        )
                        .is_some()
                {
                    if found.is_some() {
                        multiple = true;
                        return false;
                    }
                    found = Some(declaration);
                }
                true
            });
            return (!multiple).then_some(found).flatten();
        }
        let mut matches = self.implementations.iter().filter(|declaration| {
            declaration.builtin_id.is_none()
                && self
                    .implementation_bindings(declaration, &target, Some(&required))
                    .is_some()
        });
        let declaration = matches.next()?;
        matches.next().is_none().then_some(declaration)
    }

    pub fn source_trait_method(
        &self,
        target: &Type,
        required: &Type,
        member: &str,
    ) -> Option<SourceMethodId> {
        let declaration = self.source_trait_implementation(target, required)?;
        declaration
            .method_locations
            .get(member)
            .map(|(id, _)| id.clone())
    }

    pub fn overlaps_builtin_impl(&self, target: &Type, required: &Type) -> bool {
        let required = self
            .trait_instance(target, required)
            .unwrap_or_else(|| self.resolve_canonical(required));
        let check = |declaration: &ImplementationDeclaration,
                     header: Option<&cache::ResolvedImplHeader>| {
            if declaration.builtin_id.is_none() {
                return false;
            }
            let matched = match header {
                Some(h) => {
                    self.match_implementation_with_header(declaration, h, target, Some(&required))
                }
                None => self.match_implementation(declaration, target, Some(&required)),
            };
            if matched.is_some_and(|bindings| {
                self.check_requirements(
                    declaration,
                    target,
                    &bindings,
                    &RefCell::new(Query::default()),
                ) == TraitObligation::Satisfied
            }) {
                return true;
            }
            let resolved_trait = header
                .map(|h| h.trait_type.clone())
                .unwrap_or_else(|| self.resolve(&declaration.trait_type, &declaration.module));
            if declaration
                .parameters
                .iter()
                .all(|parameter| parameter.bounds.is_empty())
                && let (
                    Type::Named {
                        name: req_name,
                        arguments: req_args,
                    },
                    Type::Named {
                        name: decl_name,
                        arguments: decl_args,
                    },
                ) = (&required, resolved_trait)
                && (req_name == &decl_name
                    || crate::standard_library::builtin_trait_name(req_name).is_some_and(|left| {
                        crate::standard_library::builtin_trait_name(&decl_name) == Some(left)
                    }))
            {
                let decl_target = header
                    .map(|h| h.target.clone())
                    .unwrap_or_else(|| self.resolve(&declaration.target, &declaration.module));
                return crate::trait_check::overlap::headers(
                    (&decl_target, &decl_args),
                    (target, req_args),
                );
            }
            false
        };
        if let Some(index) = self.impl_index() {
            let mut hit = false;
            index.for_each_trait_impl(self, &required, |idx| {
                if check(&self.implementations[idx], Some(&index.headers[idx])) {
                    hit = true;
                    return false;
                }
                true
            });
            return hit;
        }
        self.implementations
            .iter()
            .any(|declaration| check(declaration, None))
    }

    /// Whether the matching standard trait implementation was generated by a derive.
    pub(crate) fn has_derived_builtin_trait(&self, target: &Type, trait_name: &str) -> bool {
        if let Some(index) = self.impl_index() {
            let mut hit = false;
            let req = Type::named(trait_name);
            index.for_each_trait_candidate(self, &req, target, |idx| {
                let declaration = &self.implementations[idx];
                if declaration.derive_origin.is_some()
                    && self
                        .match_implementation_with_header(
                            declaration,
                            &index.headers[idx],
                            target,
                            None,
                        )
                        .is_some()
                    && matches!(&index.headers[idx].trait_type,
                        Type::Named { name, .. } if !self.is_declared_type(name)
                            && crate::standard_library::builtin_trait_name(name) == Some(trait_name))
                {
                    hit = true;
                    return false;
                }
                true
            });
            return hit;
        }
        self.implementations.iter().any(|declaration| {
            declaration.derive_origin.is_some()
                && self
                    .match_implementation(declaration, target, None)
                    .is_some()
                && matches!(self.resolve(&declaration.trait_type, &declaration.module),
                    Type::Named { name, .. } if !self.is_declared_type(&name)
                        && crate::standard_library::builtin_trait_name(&name) == Some(trait_name))
        })
    }
    /// Declaration discovery only; eligibility always goes through the query.
    pub fn declares_trait(&self, owner: &str, trait_name: &str) -> bool {
        let required = self.resolve_canonical(&Type::named(trait_name));
        if let Some(index) = self.impl_index() {
            let mut hit = false;
            index.for_each_trait_impl(self, &required, |idx| {
                let header = &index.headers[idx];
                if matches!(&header.target, Type::Named { name, .. } if name == owner)
                    && header.trait_type == required
                {
                    hit = true;
                    return false;
                }
                true
            });
            return hit;
        }
        self.implementations.iter().any(|declaration| {
            matches!(self.resolve(&declaration.target, &declaration.module), Type::Named { name, .. } if name == owner)
                && self.resolve(&declaration.trait_type, &declaration.module) == required
        })
    }
    pub fn implements_trait(&self, target: &Type, trait_name: &str) -> bool {
        self.trait_obligation(target, &Type::named(trait_name)) == TraitObligation::Satisfied
    }

    /// Identify the source implementation selected by a concrete trait obligation.
    /// The returned template retains the impl's generic parameters for lookup in
    /// declaration-owned method tables.
    pub fn trait_implementation_template(&self, target: &Type, required: &Type) -> Option<Type> {
        let target = self.resolve_canonical(target);
        let required = self
            .trait_instance(&target, required)
            .unwrap_or_else(|| self.resolve_canonical(required));
        if let Some(index) = self.impl_index() {
            let mut found = None;
            let mut multiple = false;
            index.for_each_trait_candidate(self, &required, &target, |idx| {
                let declaration = &self.implementations[idx];
                let header = &index.headers[idx];
                if self
                    .implementation_bindings_with_header(
                        declaration,
                        header,
                        &target,
                        Some(&required),
                    )
                    .is_some()
                {
                    if found.is_some() {
                        multiple = true;
                        return false;
                    }
                    found = Some(header.trait_instance.clone());
                }
                true
            });
            return (!multiple).then_some(found).flatten();
        }
        let mut matches = self.implementations.iter().filter_map(|declaration| {
            self.implementation_bindings(declaration, &target, Some(&required))?;
            let declared = self.resolve(&declaration.trait_type, &declaration.module);
            let declared_target = self.resolve(&declaration.target, &declaration.module);
            Some(
                self.trait_instance(&declared_target, &declared)
                    .unwrap_or(declared),
            )
        });
        let result = matches.next()?;
        matches.next().is_none().then_some(result)
    }

    pub fn copy_fields_eligible(&self, target: &Type) -> bool {
        self.copy_types
            .fields_satisfy(target, |field| self.implements_trait(field, "Copy"))
    }

    /// Trait arguments are part of the identity; they are never erased to a name.
    /// Cache and recursion state belong to a single query, so extending a project
    /// or host declaration table cannot leave stale positive results behind.
    pub fn trait_obligation(&self, target: &Type, required: &Type) -> TraitObligation {
        let required = self
            .trait_instance(target, required)
            .unwrap_or_else(|| self.resolve_canonical(required));
        self.solve(
            &self.resolve_canonical(target),
            &required,
            &RefCell::new(Query::default()),
        )
    }

    pub(super) fn implementation_bindings_with_header(
        &self,
        declaration: &ImplementationDeclaration,
        header: &cache::ResolvedImplHeader,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        let mut bindings =
            self.match_implementation_with_header(declaration, header, target, required)?;
        if self.check_requirements(
            declaration,
            target,
            &bindings,
            &RefCell::new(Query::default()),
        ) != TraitObligation::Satisfied
        {
            return None;
        }
        let required = header.trait_type.substitute(&bindings);
        let required = self.trait_instance(target, &required).unwrap_or(required);
        if self.trait_obligation(target, &required) != TraitObligation::Satisfied {
            return None;
        }
        bindings.insert("Self".into(), target.clone());
        Some(bindings)
    }

    pub(super) fn match_implementation_with_header(
        &self,
        declaration: &ImplementationDeclaration,
        header: &cache::ResolvedImplHeader,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        if let (Some(decl_trait_key), Some(required)) = (declaration.builtin_trait_key, required) {
            let req_name = match required {
                Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => name.as_str(),
                _ => return None,
            };
            if self.is_declared_type(req_name)
                || crate::standard_library::builtin_trait_name(req_name) != Some(decl_trait_key)
            {
                return None;
            }
        }
        if let Some(decl_target_key) = declaration.builtin_target_key {
            let target_key = match target {
                Type::Integer(integer) => Some(integer.name()),
                Type::Float(float) => Some(float.name()),
                Type::String => Some("string"),
                Type::Option(_) => Some("Option"),
                Type::Result(_, _) => Some("Result"),
                Type::Named { name, .. } if !self.is_declared_type(name) => {
                    crate::standard_library::builtin_type_name(name)
                }
                _ => None,
            };
            if target_key != Some(decl_target_key) {
                return None;
            }
        }
        let mut matcher = super::impl_matching::ImplMatcher::new(&declaration.parameters);
        if !matcher.matches(&header.target, target) {
            return None;
        }
        if let Some(required) = required
            && !matcher.matches(&header.trait_instance, required)
        {
            return None;
        }
        let _ = crate::semantic::infer_callable_generics(
            &declaration.parameters,
            &mut matcher.bindings,
            |bound, known| self.resolve(&bound.substitute(known), &declaration.module),
        );
        Some(matcher.bindings)
    }

    pub(super) fn implementation_bindings(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        let mut bindings = self.match_implementation(declaration, target, required)?;
        if self.check_requirements(
            declaration,
            target,
            &bindings,
            &RefCell::new(Query::default()),
        ) != TraitObligation::Satisfied
        {
            return None;
        }
        let required = self
            .resolve(&declaration.trait_type, &declaration.module)
            .substitute(&bindings);
        let required = self.trait_instance(target, &required).unwrap_or(required);
        if self.trait_obligation(target, &required) != TraitObligation::Satisfied {
            return None;
        }
        bindings.insert("Self".into(), target.clone());
        Some(bindings)
    }

    pub(super) fn match_implementation(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        required: Option<&Type>,
    ) -> Option<HashMap<String, Type>> {
        if let (Some(decl_trait_key), Some(required)) = (declaration.builtin_trait_key, required) {
            let req_name = match required {
                Type::Named { name, .. } | Type::ConstrainedTrait { name, .. } => name.as_str(),
                _ => return None,
            };
            if self.is_declared_type(req_name)
                || crate::standard_library::builtin_trait_name(req_name) != Some(decl_trait_key)
            {
                return None;
            }
        }
        if let Some(decl_target_key) = declaration.builtin_target_key {
            let target_key = match target {
                Type::Integer(integer) => Some(integer.name()),
                Type::Float(float) => Some(float.name()),
                Type::String => Some("string"),
                Type::Option(_) => Some("Option"),
                Type::Result(_, _) => Some("Result"),
                Type::Named { name, .. } if !self.is_declared_type(name) => {
                    crate::standard_library::builtin_type_name(name)
                }
                _ => None,
            };
            if target_key != Some(decl_target_key) {
                return None;
            }
        }
        let pattern = self.resolve(&declaration.target, &declaration.module);
        let mut matcher = super::impl_matching::ImplMatcher::new(&declaration.parameters);
        if !matcher.matches(&pattern, target) {
            return None;
        }
        if let Some(required) = required {
            let declared = self.resolve(&declaration.trait_type, &declaration.module);
            // Defaults containing Self remain in the impl's parameter scope.
            let declared = self.trait_instance(&pattern, &declared).unwrap_or(declared);
            if !matcher.matches(&declared, required) {
                return None;
            }
        }
        let _ = crate::semantic::infer_callable_generics(
            &declaration.parameters,
            &mut matcher.bindings,
            |bound, known| self.resolve(&bound.substitute(known), &declaration.module),
        );
        Some(matcher.bindings)
    }

    fn check_requirements(
        &self,
        declaration: &ImplementationDeclaration,
        target: &Type,
        bindings: &HashMap<String, Type>,
        query: &RefCell<Query>,
    ) -> TraitObligation {
        for parameter in &declaration.parameters {
            let Some(actual) = bindings.get(&parameter.name) else {
                return TraitObligation::Unsatisfied;
            };
            for bound in &parameter.bounds {
                let bound = self
                    .resolve(bound, &declaration.module)
                    .substitute(bindings);
                let result = self.solve(actual, &bound, query);
                if result != TraitObligation::Satisfied {
                    return result;
                }
            }
        }
        if !declaration.field_traits.is_empty() {
            let mut outcome = TraitObligation::Unsatisfied;
            let eligible = self.copy_types.fields_satisfy(target, |field| {
                for bound in &declaration.field_traits {
                    let bound = self.resolve_canonical(bound);
                    outcome = self.solve(field, &bound, query);
                    if outcome != TraitObligation::Satisfied {
                        return false;
                    }
                }
                true
            });
            if !eligible {
                return outcome;
            }
        }
        TraitObligation::Satisfied
    }

    fn solve(&self, target: &Type, required: &Type, query: &RefCell<Query>) -> TraitObligation {
        let normalized = self
            .trait_instance(target, required)
            .unwrap_or_else(|| required.clone());
        let required = &normalized;
        let key = (target.clone(), required.clone());
        if let Some(cached) = self.cached_obligation(&key) {
            return cached;
        }
        let prior_cycle = {
            let mut state = query.borrow_mut();
            if let Some(result) = state.completed.get(&key) {
                return *result;
            }
            if state.active.len() >= 64 || !state.active.insert(key.clone()) {
                state.hit_cycle = true;
                return TraitObligation::Recursive;
            }
            std::mem::replace(&mut state.hit_cycle, false)
        };
        let result = self.solve_uncached(target, required, query);
        let sub_hit_cycle = {
            let mut state = query.borrow_mut();
            let sub = state.hit_cycle;
            state.hit_cycle = prior_cycle || sub;
            state.active.remove(&key);
            state.completed.insert(key.clone(), result);
            sub
        };
        if !sub_hit_cycle && result != TraitObligation::Recursive {
            self.store_obligation(key, result);
        }
        result
    }

    fn solve_uncached(
        &self,
        target: &Type,
        required: &Type,
        query: &RefCell<Query>,
    ) -> TraitObligation {
        use TraitObligation::*;
        if let Type::ConstrainedTrait {
            name,
            arguments,
            bindings,
        } = required
        {
            let base = Type::Named {
                name: name.clone(),
                arguments: arguments.clone(),
            };
            let base_result = self.solve(target, &base, query);
            if base_result != Satisfied {
                return base_result;
            }
            for (assoc_name, expected_ty) in bindings {
                let actual = self.resolve_canonical(&Type::Associated {
                    base: Box::new(target.clone()),
                    trait_name: Some(name.clone()),
                    trait_arguments: arguments.clone(),
                    name: assoc_name.clone(),
                    arguments: Vec::new(),
                });
                let expected = self.resolve_canonical(expected_ty);
                let compatible = super::bound_identity::same(&actual, &expected)
                    || ((has_numeric_inference(&actual) || has_numeric_inference(&expected))
                        && crate::types::merge_types(&actual, &expected).is_some());
                if !compatible {
                    return Unsatisfied;
                }
            }
            return Satisfied;
        }
        if let Type::BoundVariable { bounds, .. } = target
            && bounds.iter().any(|bound| {
                self.trait_ancestors(target, std::slice::from_ref(bound))
                    .iter()
                    .any(|bound| {
                        self.trait_instance(target, bound)
                            .is_some_and(|bound| super::bound_identity::same(&bound, required))
                    })
            })
        {
            return Satisfied;
        }
        let mut matches = 0;
        let mut failure = Unsatisfied;
        if let Some(index) = self.impl_index() {
            index.for_each_trait_candidate(self, required, target, |idx| {
                let declaration = &self.implementations[idx];
                let Some(bindings) = self.match_implementation_with_header(
                    declaration,
                    &index.headers[idx],
                    target,
                    Some(required),
                ) else {
                    return true;
                };
                match self.check_requirements(declaration, target, &bindings, query) {
                    Satisfied => matches += 1,
                    Unsatisfied => {}
                    other => failure = other,
                }
                matches <= 1
            });
        } else {
            for declaration in &self.implementations {
                let Some(bindings) = self.match_implementation(declaration, target, Some(required))
                else {
                    continue;
                };
                match self.check_requirements(declaration, target, &bindings, query) {
                    Satisfied => matches += 1,
                    Unsatisfied => {}
                    other => failure = other,
                }
            }
        }
        if matches > 1 {
            return Ambiguous;
        }
        if matches == 1 {
            if matches!(required, Type::Named { name, .. } if crate::standard_library::builtin_trait_name(name) == Some("Copy") && !self.is_declared_type(name))
                && !self.copy_types.fields_satisfy(target, |field| {
                    self.solve(field, required, query) == Satisfied
                })
            {
                return Unsatisfied;
            }
            for bound in self.trait_supertraits(target, required) {
                let result = self.solve(target, &bound, query);
                if result != Satisfied {
                    return result;
                }
            }
            return Satisfied;
        }
        if failure != Unsatisfied {
            return failure;
        }
        // Bound variables may satisfy a declaration template through their bounds.
        // They still cannot acquire concrete native implementations by fallback.
        if matches!(target, Type::Variable(_) | Type::BoundVariable { .. }) {
            return Unsatisfied;
        }
        if let Some(signature) = crate::semantic::callable_contract_signature(required) {
            return if target == &signature {
                Satisfied
            } else {
                Unsatisfied
            };
        }
        let Type::Named { name, arguments } = required else {
            return Unsatisfied;
        };
        if self.is_declared_type(name) {
            return Unsatisfied;
        }
        if let Some(fields) = rils_builtins::structural_trait_requirements(target, required) {
            return if fields
                .iter()
                .all(|field| self.solve(field, &Type::named(name), query) == Satisfied)
            {
                Satisfied
            } else {
                Unsatisfied
            };
        }
        if !arguments.is_empty() {
            if let Some(trait_name) = crate::standard_library::builtin_trait_name(name) {
                if trait_name == "From"
                    && arguments.len() == 1
                    && rils_builtins::numeric_from_supported(target, &arguments[0])
                {
                    return Satisfied;
                }
                if trait_name == "TryFrom"
                    && arguments.len() == 1
                    && rils_builtins::numeric_try_from_error(target, &arguments[0]).is_some()
                {
                    return Satisfied;
                }
            }
            let Some((implementation, bindings)) =
                self.builtin_trait_implementation(target, required)
            else {
                return Unsatisfied;
            };
            return if implementation
                .requirements
                .iter()
                .all(|(parameter, bound)| {
                    bindings.get(parameter).is_some_and(|actual| {
                        self.solve(actual, &Type::named(*bound), query) == Satisfied
                    })
                }) {
                Satisfied
            } else {
                Unsatisfied
            };
        }
        let Some(name) = crate::standard_library::builtin_trait_name(name) else {
            return Unsatisfied;
        };
        let satisfies =
            |ty: &Type, bound: &str| self.solve(ty, &Type::named(bound), query) == Satisfied;
        let supported = if name == "Clone"
            && !matches!(target, Type::Named { name, .. } if self.is_declared_type(name) && !self.host_types.contains(name))
            && satisfies(target, "Copy")
        {
            true
        } else if name == "Copy" {
            match target {
                Type::Named { name, arguments }
                    if self.host_types.contains(name) && arguments.is_empty() =>
                {
                    true
                }
                Type::Named { name, .. } if self.is_declared_type(name) => false,
                Type::Tuple(fields) => fields.iter().all(|field| satisfies(field, "Copy")),
                Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
                    satisfies(element, "Copy")
                }
                Type::Reference { mutable: false, .. }
                | Type::Function { .. }
                | Type::IntegerVariable(_)
                | Type::IntegerInference(_)
                | Type::FloatVariable(_)
                | Type::FloatInference(_) => true,
                _ => crate::standard_library::builtin_implements_with(target, name, satisfies),
            }
        } else if name == "BitFlags"
            && matches!(target, Type::Named { name, arguments } if arguments.is_empty() && self.host_flags.contains(name))
        {
            true
        } else if matches!(name, "Display" | "Debug") {
            !matches!(target, Type::Named { name, .. } if self.is_declared_type(name) && !self.host_types.contains(name))
                && crate::format_traits::implements(target, name, &|ty, bound| {
                    // The outer nominal query is already active. Only its declared
                    // backend requirements recurse, never the same obligation.
                    if ty == target && bound == name {
                        crate::standard_library::builtin_implements_with(ty, bound, satisfies)
                    } else {
                        satisfies(ty, bound)
                    }
                })
        } else {
            match target {
                Type::Tuple(elements) => {
                    matches!(name, "Default" | "Clone" | "Eq")
                        && elements.iter().all(|ty| satisfies(ty, name))
                }
                Type::Array { element, length } => {
                    crate::standard_library::builtin_implements_with(target, name, satisfies)
                        || matches!(name, "Default" | "Clone" | "Eq")
                            && (name != "Default" || crate::default::default_plan(target).is_some())
                            && (*length == 0 && name == "Default" || satisfies(element, name))
                }
                Type::Reference { mutable: false, .. } | Type::Function { .. }
                    if name == "Clone" =>
                {
                    true
                }
                Type::IntegerVariable(_) | Type::IntegerInference(_)
                    if matches!(
                        name,
                        "Clone"
                            | "Eq"
                            | "PartialEq"
                            | "Ord"
                            | "PartialOrd"
                            | "Hash"
                            | "Debug"
                            | "Display"
                            | "Default"
                            | "FromStr"
                    ) =>
                {
                    true
                }
                Type::FloatVariable(_) | Type::FloatInference(_)
                    if matches!(
                        name,
                        "Clone"
                            | "PartialEq"
                            | "PartialOrd"
                            | "Debug"
                            | "Display"
                            | "Default"
                            | "FromStr"
                    ) =>
                {
                    true
                }
                Type::Named { name, .. } if self.is_declared_type(name) => false,
                _ => crate::standard_library::builtin_implements_with(target, name, satisfies),
            }
        };
        if supported { Satisfied } else { Unsatisfied }
    }
}

fn has_numeric_inference(ty: &Type) -> bool {
    match ty {
        Type::IntegerInference(_)
        | Type::FloatInference(_)
        | Type::IntegerVariable(_)
        | Type::FloatVariable(_) => true,
        Type::Tuple(items) => items.iter().any(has_numeric_inference),
        Type::Array { element, .. }
        | Type::ArrayParameter { element, .. }
        | Type::Slice(element)
        | Type::Option(element)
        | Type::Reference { inner: element, .. } => has_numeric_inference(element),
        Type::Result(ok, err) => has_numeric_inference(ok) || has_numeric_inference(err),
        Type::Named { arguments, .. } => arguments.iter().any(has_numeric_inference),
        _ => false,
    }
}
