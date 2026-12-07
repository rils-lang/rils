//! Validate source generic applications before either backend executes a body.
use super::*;

impl Checker<'_> {
    pub(super) fn check_conditional_member(
        &mut self,
        expression: &Expr,
        arguments: Option<&[Expr]>,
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
            && matches!(&target, Type::Named { name, .. } if self.declaration_types.trait_parameters(name).is_some())
        {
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
            let arguments = arguments
                .iter()
                .map(|argument| self.syntax_type(&self.ty(argument)))
                .collect::<Vec<_>>();
            let inferred = self
                .declaration_types
                .member_call_candidates(&target, name, &arguments);
            if inferred.len() == 1 {
                return;
            }
            if inferred.len() > 1 {
                self.diagnostic(format!("method `{name}` is ambiguous for `{target}`; candidates: {}; use a qualified trait path",
                    inferred.iter().map(|(required, _)| required.to_string()).collect::<Vec<_>>().join(", ")), expression.span());
                return;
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
        for parameter in &declaration.parameters {
            let Some(actual) = bindings
                .get(&parameter.name)
                .filter(|ty| ty.is_concrete_type())
            else {
                continue;
            };
            for bound in &parameter.bounds {
                let Type::Named {
                    name: required,
                    arguments,
                } = bound
                else {
                    continue;
                };
                // Callable contracts carry argument/output types and are checked
                // by their dedicated capability checker, not marker lookup.
                if !arguments.is_empty() && rils_builtins::callable_trait_kind(required).is_some() {
                    continue;
                }
                let required = bound.substitute(&bindings);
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
        for parameter in &instance.method_parameters {
            let Some(actual) = bindings
                .get(&parameter.name)
                .filter(|ty| ty.is_concrete_type())
            else {
                continue;
            };
            for bound in &parameter.bounds {
                let resolved_bound = self
                    .declaration_types
                    .resolve(bound, &instance.method_module)
                    .substitute(&bindings);
                let Type::Named {
                    name: required,
                    arguments,
                } = &resolved_bound
                else {
                    continue;
                };
                if !arguments.is_empty() && rils_builtins::callable_trait_kind(required).is_some() {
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
}
