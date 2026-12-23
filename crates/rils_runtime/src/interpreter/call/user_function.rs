use super::*;

impl Interpreter {
    pub(in crate::interpreter) fn specialize_user_function(
        &self,
        function: Rc<UserFunction>,
        owner_target: Option<&Type>,
        method_explicit: &[Type],
        caller: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let mut bindings = function.closure.borrow().type_bindings();
        let specialize_owner = owner_target.is_some();
        let specialize_method = !method_explicit.is_empty();
        if let Some(target) = owner_target {
            let Some(owner) = &function.owner_type else {
                return Err(RuntimeError::new(
                    format!("`{}` does not accept owner type arguments", function.name),
                    span,
                ));
            };
            let target = expand_resolved_type(target, caller, span)?;
            match (owner, &target) {
                (
                    Type::Named {
                        name,
                        arguments: expected_args,
                    },
                    Type::Named {
                        arguments: actual_args,
                        ..
                    },
                ) => {
                    check_arity(
                        &format!("{} type arguments", function.name),
                        expected_args.len(),
                        expected_args.len(),
                        actual_args.len(),
                        span,
                    )?;
                    infer_type_from_type(
                        owner,
                        &Type::Named {
                            name: name.clone(),
                            arguments: actual_args.clone(),
                        },
                        &mut bindings,
                    )
                    .map_err(|message| RuntimeError::new(message, span))?;
                }
                _ => {
                    infer_type_from_type(owner, &target, &mut bindings)
                        .map_err(|message| RuntimeError::new(message, span))?;
                }
            }
        }
        let owner_count = function.owner_parameter_count;
        let method_parameters = &function.generic_parameters[owner_count..];
        if specialize_method {
            check_arity(
                &format!("{} type arguments", function.name),
                method_parameters.len(),
                method_parameters.len(),
                method_explicit.len(),
                span,
            )?;
            let explicit = method_explicit
                .iter()
                .map(|ty| expand_source_type(ty, caller, span))
                .collect::<Result<Vec<_>, _>>()?;
            bindings.extend(
                method_parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .zip(explicit),
            );
        }
        let mut checked = Vec::new();
        if specialize_owner {
            checked.extend_from_slice(&function.generic_parameters[..owner_count]);
        }
        if specialize_method {
            checked.extend_from_slice(method_parameters);
        }
        for generic in &mut checked {
            let mut remaining = Vec::new();
            for bound in &generic.bounds {
                let bound = function
                    .closure
                    .borrow()
                    .resolve_declaration_type(&bound.substitute(&bindings));
                if !specialize_owner && owner_count > 0 && !bound.is_concrete_type() {
                    continue;
                }
                if let Some(signature) =
                    rils_frontend::semantic::callable_contract_signature(&bound)
                {
                    let deferred = (specialize_owner && function.owner_type.is_some())
                        || function.typeck_results.as_ref()
                            .and_then(|types| types.callable_capabilities.parameters(function.body.span))
                            .is_some_and(|requirements| function.parameters.iter().zip(requirements).any(|(parameter, requirement)| {
                                requirement.is_some() && matches!(&parameter.type_annotation, Some(Type::Variable(name) | Type::BoundVariable { name, .. }) if name == &generic.name)
                            }));
                    if bindings.get(&generic.name) != Some(&signature) || !deferred {
                        return Err(RuntimeError::new(
                            format!(
                                "cannot specialize callable bound `{bound}` without a matching signature and parameter capability contract"
                            ),
                            span,
                        ));
                    }
                    // The shared body contract survives specialization and is
                    // checked against the actual value at each invocation.
                } else {
                    remaining.push(bound);
                }
            }
            generic.bounds = remaining;
        }
        validate_generic_bounds(&checked, &bindings, None, &function.closure, span)?;
        let mut specialized = (*function).clone();
        specialized.closure = Environment::child(function.closure.clone());
        specialized
            .closure
            .borrow_mut()
            .set_generic_bounds(&function.generic_parameters);
        specialized
            .closure
            .borrow_mut()
            .set_type_bindings(bindings.clone());
        match (specialize_owner, specialize_method) {
            (true, true) => {
                specialized.generic_parameters.clear();
                specialized.owner_type = None;
                specialized.owner_parameter_count = 0;
            }
            (true, false) => {
                specialized.generic_parameters.drain(..owner_count);
                specialized.owner_type = None;
                specialized.owner_parameter_count = 0;
            }
            (false, true) => {
                specialized.generic_parameters.truncate(owner_count);
                if owner_count == 0 {
                    specialized.owner_type = None;
                }
            }
            (false, false) => {}
        }
        for parameter in &mut specialized.parameters {
            parameter.type_annotation = parameter
                .type_annotation
                .as_ref()
                .map(|ty| {
                    expand_resolved_type(&ty.substitute(&bindings), &specialized.closure, span)
                })
                .transpose()?;
        }
        specialized.return_type = specialized
            .return_type
            .as_ref()
            .map(|ty| expand_resolved_type(&ty.substitute(&bindings), &specialized.closure, span))
            .transpose()?;
        Ok(Value::from_callable(Rc::new(specialized)))
    }

    pub(super) fn call_user_function(
        &mut self,
        function: Rc<UserFunction>,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        self.call_user_function_with_types(function, arguments, span, None, &[])
    }

    pub(in crate::interpreter) fn call_user_function_with_types(
        &mut self,
        function: Rc<UserFunction>,
        arguments: Vec<Value>,
        span: Span,
        expected: Option<&Type>,
        explicit: &[Type],
    ) -> Result<Value, RuntimeError> {
        if self.function_depth >= self.limits.max_call_depth {
            return Err(RuntimeError::new(
                format!(
                    "call stack exceeded the {} frame limit",
                    self.limits.max_call_depth
                ),
                span,
            ));
        }
        stack::grow(|| self.call_user_function_inner(function, arguments, span, expected, explicit))
    }

    fn call_user_function_inner(
        &mut self,
        function: Rc<UserFunction>,
        arguments: Vec<Value>,
        span: Span,
        expected: Option<&Type>,
        explicit: &[Type],
    ) -> Result<Value, RuntimeError> {
        check_arity(
            &function.name,
            function.parameters.len(),
            function.parameters.len(),
            arguments.len(),
            span,
        )?;
        let environment = Environment::child(function.closure.clone());
        environment
            .borrow_mut()
            .set_generic_bounds(&function.generic_parameters);
        let mut substitutions = function.closure.borrow().type_bindings();
        substitutions.extend(
            function
                .generic_parameters
                .iter()
                .map(|parameter| (parameter.name.clone(), Type::Unknown))
                .collect::<HashMap<_, _>>(),
        );
        if !explicit.is_empty() {
            check_arity(
                &format!("{} type arguments", function.name),
                function.generic_parameters.len(),
                function.generic_parameters.len(),
                explicit.len(),
                span,
            )?;
            for (parameter, ty) in function.generic_parameters.iter().zip(explicit) {
                bind_type_variable(&parameter.name, ty.clone(), &mut substitutions)
                    .map_err(|message| RuntimeError::new(message, span))?;
            }
        }
        for (parameter, argument) in function.parameters.iter().zip(&arguments) {
            if let Some(parameter_type) = &parameter.type_annotation {
                let known = substitutions
                    .iter()
                    .filter(|(_, ty)| ty.is_concrete_type())
                    .map(|(name, ty)| (name.clone(), ty.clone()))
                    .collect();
                let parameter_type = expand_resolved_type(
                    &parameter_type.substitute(&known),
                    &function.closure,
                    span,
                )?;
                infer_type_from_value(&parameter_type, argument, &mut substitutions)
                    .map_err(|message| RuntimeError::new(message, span))?;
            }
        }
        if let (Some(return_type), Some(expected)) = (&function.return_type, expected) {
            let known = substitutions
                .iter()
                .filter(|(_, ty)| !matches!(ty, Type::Unknown))
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            let resolved_return =
                expand_resolved_type(&return_type.substitute(&known), &function.closure, span)?;
            if let (Type::Result(ok_pat, err_pat), Type::Result(ok_act, err_act)) =
                (&resolved_return, expected)
            {
                if ok_act.is_concrete_type() {
                    let ok_pat =
                        expand_resolved_type(&ok_pat.substitute(&known), &function.closure, span)?;
                    infer_type_from_type(&ok_pat, ok_act, &mut substitutions)
                        .map_err(|message| RuntimeError::new(message, span))?;
                }
                if err_act.is_concrete_type() {
                    let known = substitutions
                        .iter()
                        .filter(|(_, ty)| !matches!(ty, Type::Unknown))
                        .map(|(name, ty)| (name.clone(), ty.clone()))
                        .collect();
                    let err_pat =
                        expand_resolved_type(&err_pat.substitute(&known), &function.closure, span)?;
                    infer_type_from_type(&err_pat, err_act, &mut substitutions)
                        .map_err(|message| RuntimeError::new(message, span))?;
                }
            } else if expected.is_concrete_type() {
                infer_type_from_type(&resolved_return, expected, &mut substitutions)
                    .map_err(|message| RuntimeError::new(message, span))?;
            }
        }
        rils_frontend::semantic::infer_callable_generics(
            &function.generic_parameters,
            &mut substitutions,
            |bound, known| {
                function
                    .closure
                    .borrow()
                    .resolve_declaration_type(&bound.substitute(known))
            },
        )
        .map_err(|message| RuntimeError::new(message, span))?;
        let declarations = function.closure.borrow().declaration_types();
        for _ in 0..=function.generic_parameters.len() {
            let mut changed = false;
            let known: HashMap<String, Type> = substitutions
                .iter()
                .filter(|(_, ty)| ty.is_concrete_type())
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            for parameter in &function.generic_parameters {
                let Some(actual) = substitutions
                    .get(&parameter.name)
                    .filter(|ty| ty.is_concrete_type())
                    .cloned()
                else {
                    continue;
                };
                for bound in &parameter.bounds {
                    let resolved = declarations.resolve_canonical(
                        &function
                            .closure
                            .borrow()
                            .resolve_declaration_type(&bound.substitute(&known)),
                    );
                    let Type::ConstrainedTrait {
                        name,
                        arguments,
                        bindings: assoc_bindings,
                    } = resolved
                    else {
                        continue;
                    };
                    for (assoc, expected_ty) in assoc_bindings {
                        let projected = declarations.resolve_canonical(&Type::Associated {
                            base: Box::new(actual.clone()),
                            trait_name: Some(name.clone()),
                            trait_arguments: arguments.clone(),
                            name: assoc,
                            arguments: Vec::new(),
                        });
                        if projected.is_concrete_type() {
                            let before = substitutions.clone();
                            infer_type_from_type(&expected_ty, &projected, &mut substitutions)
                                .map_err(|message| RuntimeError::new(message, span))?;
                            if substitutions != before {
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
        validate_generic_bounds(
            &function.generic_parameters,
            &substitutions,
            Some((&function.parameters, &arguments)),
            &function.closure,
            span,
        )?;
        if let Some(requirements) = function
            .typeck_results
            .as_ref()
            .and_then(|types| types.callable_capabilities.parameters(function.body.span))
        {
            for (required, value) in requirements.iter().zip(&arguments) {
                if let Some(required) = required
                    && !value
                        .callable()
                        .is_some_and(|callable| callable.capability().satisfies(*required))
                {
                    return Err(RuntimeError::new(
                        "callable argument does not satisfy the parameter capture capability",
                        span,
                    ));
                }
            }
        }
        let pending_return_bounds = function
            .generic_parameters
            .iter()
            .filter(|parameter| substitutions.get(&parameter.name) == Some(&Type::Unknown))
            .cloned()
            .collect::<Vec<_>>();
        function
            .invocation
            .begin(crate::value::callable::CallTarget::capability(
                function.as_ref(),
            ))
            .map_err(|message| RuntimeError::new(message, span))?;
        environment
            .borrow_mut()
            .set_type_bindings(substitutions.clone());
        let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
            &function.closure.borrow(),
        );
        let storage = context.storage();
        for (parameter, argument) in function.parameters.iter().zip(arguments) {
            let expected = parameter
                .type_annotation
                .as_ref()
                .map(|value| {
                    expand_resolved_type(&value.substitute(&substitutions), &function.closure, span)
                })
                .transpose()?;
            let argument = apply_type_owned(expected.as_ref(), argument, span, &parameter.name)?;
            let argument = if let Some(expected) = &expected {
                storage
                    .apply_declared(argument, expected)
                    .map_err(|message| RuntimeError::new(message, span))?
            } else {
                argument
            };
            {
                let mut env = environment.borrow_mut();
                env.define(
                    parameter.name.clone(),
                    argument,
                    parameter.mutable,
                    expected,
                );
                env.record_def_span(parameter.span, &parameter.name);
            }
        }
        self.function_depth += 1;
        let previous_expression_ids = std::mem::replace(
            &mut self.semantic_expression_ids,
            function.semantic_expression_ids.clone(),
        );
        let previous_pattern_ids = std::mem::replace(
            &mut self.semantic_pattern_ids,
            function.semantic_pattern_ids.clone(),
        );
        let previous_typeck_results =
            std::mem::replace(&mut self.typeck_results, function.typeck_results.clone());
        let result = self.execute_statements(&function.body.statements, environment.clone());
        self.semantic_expression_ids = previous_expression_ids;
        self.semantic_pattern_ids = previous_pattern_ids;
        self.typeck_results = previous_typeck_results;
        self.function_depth -= 1;
        let result = match result {
            Err(error) if error.message == TRY_RETURN_SIGNAL => {
                let mut value = self.pending_return.take().ok_or_else(|| {
                    RuntimeError::new("missing Result or Option value for `?` return", span)
                })?;
                if let Some(return_type) = &function.return_type {
                    let expected = expand_resolved_type(
                        &return_type.substitute(&substitutions),
                        &function.closure,
                        span,
                    )?;
                    if matches!(expected, Type::Option(_)) {
                        value = storage
                            .propagate_option_none(value, &expected)
                            .map_err(|message| RuntimeError::new(message, span))?;
                    } else {
                        value = storage
                            .propagate_result_error_with(value, &expected, |err_val, target_err| {
                                let source_err = Type::of_value(&err_val).ok_or_else(|| {
                                    RuntimeError::new(
                                        format!(
                                            "type mismatch: expected {target_err}, found {}",
                                            err_val.type_name()
                                        ),
                                        span,
                                    )
                                })?;
                                let from_fn = self
                                    .resolve_qualified_path(
                                        target_err,
                                        "core::convert::From",
                                        std::slice::from_ref(&source_err),
                                        "from",
                                        &environment,
                                        span,
                                    )
                                    .map_err(|_| {
                                        RuntimeError::new(
                                            format!(
                                                "type mismatch: expected {target_err}, found {source_err} (`{target_err}` does not implement `From<{source_err}>`)"
                                            ),
                                            span,
                                        )
                                    })?;
                                self.call_owned_with_type(
                                    from_fn,
                                    vec![err_val],
                                    span,
                                    environment.clone(),
                                    Some(target_err),
                                )
                                .map_err(|err| {
                                    if err.message.contains("does not implement") {
                                        RuntimeError::new(
                                            format!(
                                                "type mismatch: expected {target_err}, found {source_err} (`{target_err}` does not implement `From<{source_err}>`)"
                                            ),
                                            span,
                                        )
                                    } else {
                                        err
                                    }
                                })
                            })?
                            .map_err(|message| RuntimeError::new(message, span))?;
                    }
                }
                Ok(Flow::Return(value))
            }
            result => result,
        };
        match result {
            Ok(Flow::Value(value) | Flow::Return(value)) => {
                if value.contains_local_reference(&environment) {
                    return Err(RuntimeError::new(
                        "references cannot be returned from functions",
                        span,
                    ));
                }
                if let Some(return_type) = &function.return_type {
                    let return_type = expand_resolved_type(
                        &return_type.substitute(&substitutions),
                        &function.closure,
                        span,
                    )?;
                    infer_type_from_value(&return_type, &value, &mut substitutions)
                        .map_err(|message| RuntimeError::new(message, span))?;
                }
                let return_templates = function
                    .return_type
                    .as_ref()
                    .map(|ty| vec![(ty, &value)])
                    .unwrap_or_default();
                validate_generic_bounds_with_templates(
                    &pending_return_bounds,
                    &substitutions,
                    &return_templates,
                    &function.closure,
                    span,
                )?;
                let expected = function
                    .return_type
                    .as_ref()
                    .map(|value| {
                        expand_resolved_type(
                            &value.substitute(&substitutions),
                            &function.closure,
                            span,
                        )
                    })
                    .transpose()?;
                let value = apply_type_owned(
                    expected.as_ref(),
                    value,
                    span,
                    &format!("return value of `{}`", function.name),
                )?;
                if let Some(expected) = expected {
                    storage
                        .apply_declared(value, &expected)
                        .map_err(|message| RuntimeError::new(message, span))
                } else {
                    Ok(value)
                }
            }
            Ok(Flow::Break(_) | Flow::Continue) => Err(RuntimeError::new(
                "loop control cannot escape a function",
                span,
            )),
            Err(mut error) => {
                error.stack.push(function.name.clone());
                Err(error)
            }
        }
    }
}
