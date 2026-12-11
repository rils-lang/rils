//! Validate source generic applications before either backend executes a body.
use super::*;

impl Checker<'_> {
    pub(super) fn check_conditional_member(
        &mut self,
        expression: &Expr,
        arguments: Option<&[Expr]>,
        call_result: Option<&Type>,
    ) {
        let (target, name) = match expression {
            Expr::Member { object, name, .. } => (self.ty(object), name),
            Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } => {
                let Some((name, owner)) = segments.split_last() else {
                    return;
                };
                if owner.is_empty() {
                    return;
                }
                let arguments = match expression {
                    Expr::GenericPath {
                        owner_arguments, ..
                    } => owner_arguments.clone(),
                    _ => Vec::new(),
                };
                (
                    Type::Named {
                        name: owner.join("::"),
                        arguments,
                    },
                    name,
                )
            }
            _ => return,
        };
        let target = self.syntax_type(&target);
        let target = self.declaration_types.member_target(&target, name).clone();
        if matches!(expression, Expr::Path { .. } | Expr::GenericPath { .. })
            && let Type::Named {
                name: trait_name, ..
            } = &target
            && self
                .declaration_types
                .trait_parameters(trait_name)
                .is_some()
        {
            if self
                .declaration_types
                .trait_receiver_mode(&target, name)
                .is_none()
                && !expression.span().source.is_generated()
                && let Some(call_args) = arguments
                && let Some(result_ty) = call_result
            {
                let assumptions = self.generic_assumptions();
                let resolved_result = self
                    .declaration_types
                    .resolve_canonical(result_ty)
                    .substitute(&assumptions);
                let actual_target = if matches!(
                    crate::standard_library::builtin_trait_name(trait_name),
                    Some("TryFrom" | "FromStr")
                ) && let Type::Result(ok, _) = &resolved_result
                {
                    ok.as_ref()
                } else {
                    &resolved_result
                };
                if actual_target.is_type_witness() {
                    let arg_types = call_args
                        .iter()
                        .map(|arg| self.syntax_type(&self.ty(arg)).substitute(&assumptions))
                        .collect::<Vec<_>>();
                    if arg_types.iter().all(Type::is_type_witness) {
                        let candidates = self
                            .declaration_types
                            .associated_trait_call_candidates(
                                actual_target,
                                name,
                                &arg_types,
                                Some(&resolved_result),
                            )
                            .into_iter()
                            .filter(|(_, candidate_trait, _)| {
                                matches!(candidate_trait, Type::Named { name: cand, .. } if cand == trait_name
                                    || crate::standard_library::builtin_trait_name(cand).is_some_and(|l| {
                                        crate::standard_library::builtin_trait_name(trait_name) == Some(l)
                                    }))
                            })
                            .collect::<Vec<_>>();
                        if candidates.is_empty() {
                            let message = format!(
                                "type `{actual_target}` does not implement required trait `{trait_name}` for method `{name}`"
                            );
                            self.generic_type_diagnostics
                                .push(AnalysisDiagnostic::error(
                                    message.clone(),
                                    expression.span(),
                                ));
                            self.diagnostic(message, expression.span());
                        }
                    }
                }
            }
            // Trait::method names the obligation; its receiver is an argument,
            // not an instance of the trait declaration itself.
            return;
        }
        let bounds = match &target {
            Type::BoundVariable { bounds, .. } => Some(bounds.clone()),
            Type::Variable(name) | Type::Named { name, .. } => {
                self.generic_bounds.get(name).cloned()
            }
            _ => None,
        };
        if let Some(bounds) = bounds {
            let bounds = bounds
                .iter()
                .map(|bound| self.syntax_type(bound))
                .collect::<Vec<_>>();
            let candidates = self
                .declaration_types
                .bound_member_candidates(&bounds, &target, name);
            if candidates.len() > 1 {
                let message = format!(
                    "method `{name}` is ambiguous for `{target}`; candidates: {}; use a qualified trait path",
                    candidates
                        .iter()
                        .map(|(owner, _)| owner.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                self.generic_type_diagnostics
                    .push(AnalysisDiagnostic::error(
                        message.clone(),
                        expression.span(),
                    ));
                self.diagnostic(message, expression.span());
            }
            return;
        }
        if matches!(expression, Expr::Member { .. })
            && self.declaration_types.has_field(&target, name)
        {
            return;
        }
        if matches!(expression, Expr::Path { .. } | Expr::GenericPath { .. })
            && let Some(call_args) = arguments
        {
            let assumptions = self.generic_assumptions();
            let mut owner = target.clone();
            if let Type::Named {
                name: owner_name,
                arguments: owner_args,
            } = &mut owner
                && owner_args.is_empty()
            {
                if let Some(params) = self.declaration_types.type_parameter_names(owner_name) {
                    owner_args.extend(
                        params
                            .into_iter()
                            .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                    );
                } else if let Some(builtin) =
                    crate::standard_library::builtin_named_declaration(owner_name)
                {
                    owner_args.extend(
                        builtin
                            .type_parameters
                            .iter()
                            .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                    );
                }
            }
            let arg_types = call_args
                .iter()
                .map(|argument| {
                    self.syntax_type(&self.ty(argument))
                        .substitute(&assumptions)
                })
                .collect::<Vec<_>>();
            let resolved_result = call_result.map(|ty| {
                self.declaration_types
                    .resolve_canonical(ty)
                    .substitute(&assumptions)
            });
            let inferred = self.declaration_types.associated_trait_call_candidates(
                &owner,
                name,
                &arg_types,
                resolved_result.as_ref(),
            );
            if inferred.len() == 1 {
                return;
            }
            if inferred.len() > 1 {
                self.diagnostic(
                    format!(
                        "method `{name}` is ambiguous for `{target}`; candidates: {}; use a qualified trait path",
                        inferred
                            .iter()
                            .map(|(_, required, _)| required.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    expression.span(),
                );
                return;
            }
        }
        let Some(candidates) = self.declaration_types.member_candidates(&target, name) else {
            return;
        };
        let available = candidates
            .iter()
            .filter(|(_, result)| *result == crate::semantic::TraitObligation::Satisfied)
            .collect::<Vec<_>>();
        if available.len() != 1
            && available.windows(2).all(|pair| matches!((&pair[0].0, &pair[1].0), (Type::Named { name: left, .. }, Type::Named { name: right, .. }) if left == right))
            && let Some(arguments) = arguments.filter(|_| matches!(expression, Expr::Member { .. }))
        {
            let assumptions = self.generic_assumptions();
            let arguments = arguments
                .iter()
                .map(|argument| self.syntax_type(&self.ty(argument)).substitute(&assumptions))
                .collect::<Vec<_>>();
            let resolved_result = call_result.map(|ty| {
                self.declaration_types
                    .resolve_canonical(ty)
                    .substitute(&assumptions)
            });
            let inferred = self.declaration_types.member_call_candidates_with_result(
                &target,
                name,
                &arguments,
                resolved_result.as_ref(),
            );
            if inferred.len() == 1 {
                return;
            }
            if inferred.len() > 1 {
                self.diagnostic(format!("method `{name}` is ambiguous for `{target}`; candidates: {}; use a qualified trait path",
                    inferred.iter().map(|(required, _)| required.to_string()).collect::<Vec<_>>().join(", ")), expression.span());
                return;
            }
            if available.is_empty()
                && let Some(result_ty) = resolved_result.as_ref()
                && target.is_concrete_type()
            {
                if name == "into" && result_ty.is_concrete_type() {
                    self.diagnostic(
                        format!(
                            "type `{target}` does not implement required trait `core::convert::Into<{result_ty}>`"
                        ),
                        expression.span(),
                    );
                    return;
                }
                if name == "try_into"
                    && let Type::Result(ok, _) = result_ty
                    && ok.is_concrete_type()
                {
                    self.diagnostic(
                        format!(
                            "type `{target}` does not implement required trait `core::convert::TryInto<{ok}>`"
                        ),
                        expression.span(),
                    );
                    return;
                }
            }
        }
        match available.len() {
            1 => {},
            0 => self.diagnostic(format!("type `{target}` does not implement required trait for method `{name}`; candidates: {}",
                candidates.iter().map(|(required, result)| format!("{required} ({result:?})")).collect::<Vec<_>>().join(", ")), expression.span()),
            _ => self.diagnostic(format!("method `{name}` is ambiguous for `{target}`; candidates: {}; use a qualified trait path",
                available.iter().map(|(required, _)| required.to_string()).collect::<Vec<_>>().join(", ")), expression.span()),
        }
    }

    pub(super) fn check_generic_call(&mut self, callee: &Expr, arguments: &[Expr], result: &Type) {
        if self.value_bindings.contains(&callee.span()) {
            return;
        }
        if let Expr::Member {
            object,
            name,
            arguments: explicit,
            span,
        } = callee
        {
            self.check_member_generic_call(
                callee, object, name, explicit, arguments, result, *span,
            );
            return;
        }
        let (name, segments, owner_explicit, explicit) = match callee {
            Expr::Variable { name, .. } => (name.clone(), None, &[][..], None),
            Expr::Path { segments, .. } => (segments.join("::"), Some(segments), &[][..], None),
            Expr::GenericPath {
                segments,
                owner_arguments,
                arguments,
                ..
            } => (
                segments.join("::"),
                Some(segments),
                owner_arguments.as_slice(),
                (!arguments.is_empty()).then_some(arguments),
            ),
            _ => return,
        };
        // GenericPath's expression span includes type arguments; the resolved
        // symbol retains the identifier's span. Never re-resolve a local
        // binding through the module namespace, even if its name also exists there.
        let declaration = match self.function_bindings.get(&name, callee.span()) {
            Some(definition) => self.declaration_types.function_by_definition(definition),
            None => self.declaration_types.function(&name, &self.module_path),
        };
        let Some(declaration) = declaration else {
            if let Some(explicit) = explicit
                && owner_explicit.is_empty()
            {
                let path = self
                    .host_types
                    .resolved_expression_path(callee)
                    .map(|segments| segments.join("::"))
                    .unwrap_or(name.clone());
                let path = self
                    .declaration_types
                    .function_path(&path, &self.module_path)
                    .unwrap_or(path);
                if let Some(declaration) = rils_builtins::builtin_function(&path)
                    && declaration.type_parameters.len() != explicit.len()
                {
                    self.diagnostic(
                        format!(
                            "`{path}` expects {} type arguments, found {}",
                            declaration.type_parameters.len(),
                            explicit.len()
                        ),
                        callee.span(),
                    );
                    return;
                }
            }
            if let Some(segments) = segments
                && let Some((member, owner_segments)) =
                    segments.split_last().filter(|(_, owner)| !owner.is_empty())
            {
                self.check_associated_generic_call(
                    callee,
                    owner_segments,
                    member,
                    owner_explicit,
                    explicit.map(Vec::as_slice).unwrap_or(&[]),
                    arguments,
                    result,
                );
            }
            return;
        };
        if !owner_explicit.is_empty() {
            self.diagnostic(
                format!("type arguments are not allowed before function `{name}`"),
                callee.span(),
            );
            return;
        }
        if let Some(explicit) = explicit
            && explicit.len() != declaration.parameters.len()
        {
            self.diagnostic(
                format!(
                    "`{name}` expects {} type arguments, found {}",
                    declaration.parameters.len(),
                    explicit.len()
                ),
                callee.span(),
            );
            return;
        }
        let mut bindings = HashMap::new();
        if let Some(explicit) = explicit {
            for (parameter, ty) in declaration.parameters.iter().zip(explicit) {
                bindings.insert(parameter.name.clone(), self.syntax_type(ty));
            }
        }
        if let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = &declaration.signature
        {
            for (expected, argument) in parameters.iter().zip(arguments) {
                if let Err(message) = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&expected.substitute(&bindings)),
                    &self.ty(argument),
                    &mut bindings,
                ) {
                    self.diagnostic(message, argument.span());
                }
            }
            if result.is_concrete_type()
                && let Err(message) = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&return_type.substitute(&bindings)),
                    result,
                    &mut bindings,
                )
            {
                self.diagnostic(message, callee.span());
            }
        }
        self.infer_constrained_trait_bindings(&declaration.parameters, &mut bindings);
        for parameter in &declaration.parameters {
            let Some(actual) = bindings
                .get(&parameter.name)
                .filter(|ty| ty.is_concrete_type())
            else {
                continue;
            };
            for bound in &parameter.bounds {
                if let Type::Named {
                    name: required,
                    arguments,
                } = bound
                    && !arguments.is_empty()
                    && rils_builtins::callable_trait_kind(required).is_some()
                {
                    continue;
                }
                if !matches!(bound, Type::Named { .. } | Type::ConstrainedTrait { .. }) {
                    continue;
                }
                let required = self
                    .declaration_types
                    .resolve_canonical(&bound.substitute(&bindings));
                if self.declaration_types.trait_obligation(actual, &required)
                    != crate::semantic::TraitObligation::Satisfied
                {
                    self.diagnostic(
                        format!("type `{actual}` does not implement required trait `{required}`"),
                        callee.span(),
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_associated_generic_call(
        &mut self,
        callee: &Expr,
        owner_segments: &[String],
        member: &str,
        owner_explicit: &[Type],
        method_explicit: &[Type],
        arguments: &[Expr],
        result: &Type,
    ) {
        if owner_explicit.is_empty() && method_explicit.is_empty() {
            return;
        }
        let owner_name = owner_segments.join("::");
        if !owner_explicit.is_empty()
            && let Some((minimum, maximum)) = self
                .declaration_types
                .type_parameter_range(&owner_name, &self.module_path)
            && !(minimum..=maximum).contains(&owner_explicit.len())
        {
            let message = if minimum == maximum {
                format!(
                    "`{owner_name}` expects {minimum} type arguments, found {}",
                    owner_explicit.len()
                )
            } else {
                format!(
                    "`{owner_name}` expects {minimum}..={maximum} type arguments, found {}",
                    owner_explicit.len()
                )
            };
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), callee.span()));
            self.diagnostic(message, callee.span());
            return;
        }
        let mut owner = self.declaration_types.associated_owner(
            &Type::Named {
                name: owner_name,
                arguments: owner_explicit
                    .iter()
                    .map(|ty| self.syntax_type(ty))
                    .collect(),
            },
            &self.module_path,
        );
        if let Type::Named { name, arguments } = &mut owner
            && arguments.is_empty()
            && let Some(parameters) = self.declaration_types.type_parameter_names(name)
        {
            arguments.extend(
                parameters
                    .into_iter()
                    .map(|p| Type::Variable(format!("#owner:{name}:{p}"))),
            );
        }
        let instance = match self
            .declaration_types
            .source_method_instance(&owner, member)
        {
            Some(instance) => instance,
            None if owner_explicit.is_empty() && owner_segments != ["Self"] => {
                let Some(instance) = self
                    .declaration_types
                    .inherent_method_template(&owner, member)
                else {
                    return;
                };
                instance
            }
            None => return,
        };
        if !method_explicit.is_empty() && method_explicit.len() != instance.method_parameters.len()
        {
            let message = format!(
                "`{member}` expects {} type arguments, found {}",
                instance.method_parameters.len(),
                method_explicit.len()
            );
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), callee.span()));
            self.diagnostic(message, callee.span());
            return;
        }
        if instance.method_parameters.is_empty() {
            return;
        }
        let mut bindings = instance.bindings.clone();
        for (parameter, ty) in instance.method_parameters.iter().zip(method_explicit) {
            bindings.insert(parameter.name.clone(), self.syntax_type(ty));
        }
        if let Some(signature) = &instance.signature
            && let Type::Function {
                parameters: Some(parameters),
                return_type,
            } = signature
        {
            let mut full_parameters = parameters.clone();
            if let Some(receiver) = &instance.receiver {
                full_parameters.insert(0, receiver.clone());
            }
            for (expected, argument) in full_parameters.iter().zip(arguments) {
                let _ = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&expected.substitute(&bindings)),
                    &self.ty(argument),
                    &mut bindings,
                );
            }
            if result.is_concrete_type() {
                let _ = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&return_type.substitute(&bindings)),
                    result,
                    &mut bindings,
                );
            }
        }
        let _ = crate::semantic::infer_callable_generics(
            &instance.method_parameters,
            &mut bindings,
            |bound, known| {
                self.declaration_types.resolve_canonical(
                    &self
                        .declaration_types
                        .resolve(bound, &instance.method_module)
                        .substitute(known),
                )
            },
        );
        self.infer_constrained_trait_bindings(&instance.method_parameters, &mut bindings);
        for parameter in &instance.method_parameters {
            let Some(actual) = bindings
                .get(&parameter.name)
                .filter(|ty| ty.is_concrete_type())
            else {
                continue;
            };
            for bound in &parameter.bounds {
                let resolved_bound = self.declaration_types.resolve_canonical(
                    &self
                        .declaration_types
                        .resolve(bound, &instance.method_module)
                        .substitute(&bindings),
                );
                if let Type::Named {
                    name: required,
                    arguments,
                } = &resolved_bound
                    && !arguments.is_empty()
                    && rils_builtins::callable_trait_kind(required).is_some()
                {
                    continue;
                }
                if !matches!(
                    resolved_bound,
                    Type::Named { .. } | Type::ConstrainedTrait { .. }
                ) {
                    continue;
                }
                if self
                    .declaration_types
                    .trait_obligation(actual, &resolved_bound)
                    != crate::semantic::TraitObligation::Satisfied
                {
                    let message = format!(
                        "type `{actual}` does not implement required trait `{resolved_bound}`"
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), callee.span()));
                    self.diagnostic(message, callee.span());
                }
            }
        }
    }

    pub(super) fn generic_assumptions(&self) -> HashMap<String, Type> {
        self.generic_bounds
            .iter()
            .map(|(name, bounds)| {
                (
                    name.clone(),
                    Type::BoundVariable {
                        name: name.clone(),
                        bounds: bounds.iter().map(|bound| self.syntax_type(bound)).collect(),
                    },
                )
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn check_member_generic_call(
        &mut self,
        callee: &Expr,
        object: &Expr,
        name: &str,
        explicit: &[Type],
        arguments: &[Expr],
        result: &Type,
        span: Span,
    ) {
        let assumptions = self.generic_assumptions();
        let receiver = self
            .declaration_types
            .resolve_canonical(&self.ty(object))
            .substitute(&assumptions);
        if receiver == Type::Unknown {
            return;
        }
        let (target, _) = self
            .declaration_types
            .resolve_member_target(&receiver, name);
        let arg_types = arguments
            .iter()
            .map(|arg| {
                self.declaration_types
                    .resolve_canonical(&self.ty(arg))
                    .substitute(&assumptions)
            })
            .collect::<Vec<_>>();
        let resolved_result = self
            .declaration_types
            .resolve_canonical(result)
            .substitute(&assumptions);

        let mut method_parameters: Vec<crate::ast::GenericParameter> = Vec::new();
        let mut method_module: Vec<String> = Vec::new();
        let mut bindings: HashMap<String, Type> = HashMap::from([("Self".into(), target.clone())]);
        let mut signature: Option<Type> = None;
        let mut trait_name_for_assoc = String::new();

        if let Some(instance) = self.declaration_types.source_method_instance(&target, name) {
            method_parameters = instance.method_parameters;
            method_module = instance.method_module;
            bindings.extend(instance.bindings);
            signature = instance.signature;
        } else if let Some((implementation, method, impl_bindings)) = self
            .declaration_types
            .builtin_inherent_impl_match(&target, name)
        {
            method_parameters = method.generic_parameters.clone();
            method_module = implementation.module.clone();
            bindings.extend(impl_bindings);
            let params = method
                .parameters
                .iter()
                .skip(usize::from(
                    method.parameters.first().is_some_and(|p| p.name == "self"),
                ))
                .map(|param| {
                    param
                        .type_annotation
                        .as_ref()
                        .map(|ty| {
                            self.declaration_types
                                .resolve(ty, &implementation.module)
                                .substitute(&bindings)
                        })
                        .unwrap_or(Type::Unknown)
                })
                .collect::<Vec<_>>();
            let ret = method
                .return_type
                .as_ref()
                .map(|ty| {
                    self.declaration_types
                        .resolve(ty, &implementation.module)
                        .substitute(&bindings)
                })
                .unwrap_or(Type::Unit);
            signature = Some(Type::function(params, ret));
        } else if let Type::BoundVariable { bounds, .. } = &target {
            let candidates = self
                .declaration_types
                .bound_member_candidates(bounds, &target, name);
            if let [(owner, sig)] = candidates.as_slice() {
                if let Some(params) = self.declaration_types.trait_method_parameters(owner, name) {
                    method_parameters = params;
                }
                if let Type::Named {
                    name: owner_name, ..
                } = owner
                {
                    trait_name_for_assoc = owner_name.clone();
                }
                signature = Some(sig.clone());
            }
        } else {
            let defaults =
                crate::standard_library::builtin_trait_default_candidates(name, |owner| {
                    self.declaration_types.implements_trait(&target, owner)
                });
            if let [(trait_name, _)] = defaults.as_slice() {
                let required = Type::named(*trait_name);
                if let Some(params) = self
                    .declaration_types
                    .trait_method_parameters(&required, name)
                {
                    method_parameters = params;
                }
                trait_name_for_assoc = (*trait_name).to_owned();
                signature = self
                    .declaration_types
                    .trait_member_type(&required, &target, name);
            } else if let [(owner, _)] =
                crate::standard_library::native_trait_method_candidates(name, |owner| {
                    self.declaration_types.implements_trait(&target, owner)
                })
                .as_slice()
            {
                let required = Type::named(owner.as_str());
                if let Some(params) = self
                    .declaration_types
                    .trait_method_parameters(&required, name)
                {
                    method_parameters = params;
                }
                trait_name_for_assoc = owner.clone();
                signature = self
                    .declaration_types
                    .trait_member_type(&required, &target, name);
            } else if let Some(builtin) =
                crate::standard_library::builtin_member_for_type(&target, name)
            {
                if !explicit.is_empty() && explicit.len() != builtin.type_parameters.len() {
                    let message = format!(
                        "`{name}` expects {} type arguments, found {}",
                        builtin.type_parameters.len(),
                        explicit.len()
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), span));
                    self.diagnostic(message, span);
                }
                return;
            } else if let Some(candidates) = self.declaration_types.member_candidates(&target, name)
            {
                let eligible = candidates
                    .iter()
                    .filter(|(_, status)| *status == crate::semantic::TraitObligation::Satisfied)
                    .collect::<Vec<_>>();
                let selected_trait = if let [(required, _)] = eligible.as_slice() {
                    Some((*required).clone())
                } else {
                    let inferred = self.declaration_types.member_call_candidates_with_result(
                        &target,
                        name,
                        &arg_types,
                        Some(&resolved_result),
                    );
                    if let [(required, _)] = inferred.as_slice() {
                        Some(required.clone())
                    } else {
                        None
                    }
                };
                if let Some(required) = selected_trait {
                    if let Some(params) = self
                        .declaration_types
                        .trait_method_parameters(&required, name)
                    {
                        method_parameters = params;
                    }
                    if let Type::Named {
                        name: owner_name,
                        arguments: trait_args,
                    } = &required
                    {
                        trait_name_for_assoc = owner_name.clone();
                        if let Some(trait_params) =
                            self.declaration_types.trait_parameters(owner_name)
                        {
                            for (p, arg) in trait_params.iter().zip(trait_args) {
                                bindings.insert(p.name.clone(), arg.clone());
                            }
                        }
                    }
                    signature = self
                        .declaration_types
                        .trait_member_type(&required, &target, name);
                }
            }
        }

        if !explicit.is_empty() && explicit.len() != method_parameters.len() {
            let message = format!(
                "`{name}` expects {} type arguments, found {}",
                method_parameters.len(),
                explicit.len()
            );
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), span));
            self.diagnostic(message, span);
            return;
        }
        if method_parameters.is_empty() {
            return;
        }
        for (parameter, ty) in method_parameters.iter().zip(explicit) {
            bindings.insert(
                parameter.name.clone(),
                self.syntax_type(ty).substitute(&assumptions),
            );
        }
        if crate::standard_library::builtin_trait_name(&trait_name_for_assoc) == Some("Iterator")
            && matches!(name, "copied" | "cloned")
            && !explicit.is_empty()
            && let Some(inner) = crate::standard_library::iterator_copied_or_cloned_item(
                &self.declaration_types,
                &target,
                name,
            )
            && let Some(actual_t) = bindings.get("T")
            && actual_t.is_concrete_type()
            && inner.is_concrete_type()
            && actual_t != &inner
        {
            let message = format!(
                "method `{name}` yields `{inner}` for this iterator, cannot instantiate as `{actual_t}`"
            );
            self.generic_type_diagnostics
                .push(AnalysisDiagnostic::error(message.clone(), span));
            self.diagnostic(message, span);
        }
        if let Some(Type::Function {
            parameters: Some(formal),
            return_type,
        }) = &signature
        {
            for (expected, actual) in formal.iter().zip(&arg_types) {
                let _ = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&expected.substitute(&bindings)),
                    actual,
                    &mut bindings,
                );
            }
            if resolved_result.is_type_witness() {
                let _ = crate::types::infer_generic_arguments(
                    &self
                        .declaration_types
                        .resolve_canonical(&return_type.substitute(&bindings)),
                    &resolved_result,
                    &mut bindings,
                );
            }
            if let (Type::Result(ok_pat, err_pat), Type::Result(ok_res, err_res)) =
                (return_type.as_ref(), &resolved_result)
            {
                if ok_res.is_type_witness() {
                    let _ = crate::types::infer_generic_arguments(
                        &self
                            .declaration_types
                            .resolve_canonical(&ok_pat.substitute(&bindings)),
                        ok_res,
                        &mut bindings,
                    );
                }
                if err_res.is_type_witness() {
                    let _ = crate::types::infer_generic_arguments(
                        &self
                            .declaration_types
                            .resolve_canonical(&err_pat.substitute(&bindings)),
                        err_res,
                        &mut bindings,
                    );
                }
            }
        }
        let _ = crate::semantic::infer_callable_generics(
            &method_parameters,
            &mut bindings,
            |bound, known| {
                let resolved = crate::trait_defaults::resolve_associated_type(
                    self.declaration_types.resolve(bound, &method_module),
                    &target,
                    &trait_name_for_assoc,
                    &[],
                );
                self.declaration_types
                    .resolve_canonical(&resolved.substitute(known))
            },
        );
        self.infer_constrained_trait_bindings(&method_parameters, &mut bindings);
        for parameter in &method_parameters {
            let Some(actual) = bindings.get(&parameter.name).filter(|ty| {
                ty.is_concrete_type()
                    || matches!(ty, Type::BoundVariable { name, .. } if self.generic_bounds.contains_key(name))
            }) else {
                continue;
            };
            for bound in &parameter.bounds {
                let resolved_bound = crate::trait_defaults::resolve_associated_type(
                    self.declaration_types.resolve(bound, &method_module),
                    &target,
                    &trait_name_for_assoc,
                    &[],
                );
                let resolved_bound = self
                    .declaration_types
                    .resolve_canonical(&resolved_bound.substitute(&bindings));
                if let Type::Named {
                    name: required,
                    arguments,
                } = &resolved_bound
                    && !arguments.is_empty()
                    && rils_builtins::callable_trait_kind(required).is_some()
                {
                    continue;
                }
                if !matches!(
                    resolved_bound,
                    Type::Named { .. } | Type::ConstrainedTrait { .. }
                ) {
                    continue;
                }
                if self
                    .declaration_types
                    .trait_obligation(actual, &resolved_bound)
                    != crate::semantic::TraitObligation::Satisfied
                {
                    let message = format!(
                        "type `{actual}` does not implement required trait `{resolved_bound}`"
                    );
                    self.generic_type_diagnostics
                        .push(AnalysisDiagnostic::error(message.clone(), callee.span()));
                    self.diagnostic(message, callee.span());
                }
            }
        }
    }

    fn infer_constrained_trait_bindings(
        &self,
        parameters: &[crate::ast::GenericParameter],
        bindings: &mut HashMap<String, Type>,
    ) {
        for _ in 0..=parameters.len() {
            let mut changed = false;
            for parameter in parameters {
                let Some(actual) = bindings
                    .get(&parameter.name)
                    .filter(|ty| ty.is_type_witness())
                    .cloned()
                else {
                    continue;
                };
                for bound in &parameter.bounds {
                    let resolved = self
                        .declaration_types
                        .resolve_canonical(&self.syntax_type(bound).substitute(bindings));
                    let Type::ConstrainedTrait {
                        name,
                        arguments,
                        bindings: assoc_bindings,
                    } = resolved
                    else {
                        continue;
                    };
                    for (assoc, expected_ty) in assoc_bindings {
                        let projected =
                            self.declaration_types.resolve_canonical(&Type::Associated {
                                base: Box::new(actual.clone()),
                                trait_name: Some(name.clone()),
                                trait_arguments: arguments.clone(),
                                name: assoc,
                                arguments: Vec::new(),
                            });
                        if projected.is_type_witness() {
                            let before = bindings.clone();
                            let _ = crate::types::infer_generic_arguments(
                                &expected_ty,
                                &projected,
                                bindings,
                            );
                            if *bindings != before {
                                changed = true;
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
}
