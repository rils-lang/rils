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
                    Expr::GenericPath { arguments, .. } => arguments.clone(),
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
        let (name, explicit) = match callee {
            Expr::Variable { name, .. } => (name.clone(), None),
            Expr::Path { segments, .. } => (segments.join("::"), None),
            Expr::GenericPath {
                segments,
                arguments,
                ..
            } => (segments.join("::"), Some(arguments)),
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
            if let Some(explicit) = explicit {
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
                }
            }
            return;
        };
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
}
