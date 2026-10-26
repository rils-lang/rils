use super::*;

const INTERPRETER_STACK_RED_ZONE: usize = 128 * 1024;
const INTERPRETER_STACK_SEGMENT: usize = 2 * 1024 * 1024;

impl Interpreter {
    pub(in crate::interpreter) fn specialize_user_function(
        &self,
        function: Rc<UserFunction>,
        explicit: &[Type],
        caller: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let (arity, fixed_count) = match &function.owner_type {
            Some(Type::Named { arguments, .. }) => {
                (arguments.len(), function.owner_parameter_count)
            }
            _ => (
                function.generic_parameters.len(),
                function.generic_parameters.len(),
            ),
        };
        check_arity(
            &format!("{} type arguments", function.name),
            arity,
            arity,
            explicit.len(),
            span,
        )?;
        let caller_bindings = caller.borrow().type_bindings();
        let mut bindings = function.closure.borrow().type_bindings();
        let explicit = explicit
            .iter()
            .map(|ty| expand_type_aliases(&ty.substitute(&caller_bindings), caller, span))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(owner @ Type::Named { name, .. }) = &function.owner_type {
            infer_type_from_type(
                owner,
                &Type::Named {
                    name: name.clone(),
                    arguments: explicit,
                },
                &mut bindings,
            )
            .map_err(|message| RuntimeError::new(message, span))?;
        } else {
            bindings.extend(
                function
                    .generic_parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .zip(explicit),
            );
        }
        validate_generic_bounds(
            &function.generic_parameters[..fixed_count],
            &bindings,
            None,
            &function.closure,
            span,
        )?;
        let mut specialized = (*function).clone();
        specialized.semantic_expression_ids = function
            .semantic_expression_ids
            .as_ref()
            .map(|ids| ids.for_cloned_block(&function.body, &specialized.body));
        specialized.closure = Environment::child(function.closure.clone());
        specialized
            .closure
            .borrow_mut()
            .set_generic_bounds(&function.generic_parameters);
        specialized
            .closure
            .borrow_mut()
            .set_type_bindings(bindings.clone());
        specialized.generic_parameters.drain(..fixed_count);
        specialized.owner_type = None;
        specialized.owner_parameter_count = 0;
        for parameter in &mut specialized.parameters {
            parameter.type_annotation = parameter
                .type_annotation
                .as_ref()
                .map(|ty| {
                    expand_type_aliases(&ty.substitute(&bindings), &specialized.closure, span)
                })
                .transpose()?;
        }
        specialized.return_type = specialized
            .return_type
            .as_ref()
            .map(|ty| expand_type_aliases(&ty.substitute(&bindings), &specialized.closure, span))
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
        stacker::maybe_grow(
            INTERPRETER_STACK_RED_ZONE,
            INTERPRETER_STACK_SEGMENT,
            || self.call_user_function_inner(function, arguments, span, expected, explicit),
        )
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
                let parameter_type = expand_type_aliases(
                    &parameter_type.substitute(&known),
                    &function.closure,
                    span,
                )?;
                infer_type_from_value(&parameter_type, argument, &mut substitutions)
                    .map_err(|message| RuntimeError::new(message, span))?;
            }
        }
        if let (Some(return_type), Some(expected)) = (&function.return_type, expected)
            && expected.is_concrete_type()
        {
            let known = substitutions
                .iter()
                .filter(|(_, ty)| !matches!(ty, Type::Unknown))
                .map(|(name, ty)| (name.clone(), ty.clone()))
                .collect();
            let return_type =
                expand_type_aliases(&return_type.substitute(&known), &function.closure, span)?;
            infer_type_from_type(&return_type, expected, &mut substitutions)
                .map_err(|message| RuntimeError::new(message, span))?;
        }
        validate_generic_bounds(
            &function.generic_parameters,
            &substitutions,
            Some((&function.parameters, &arguments)),
            &function.closure,
            span,
        )?;
        let pending_return_bounds = function
            .generic_parameters
            .iter()
            .filter(|parameter| substitutions.get(&parameter.name) == Some(&Type::Unknown))
            .cloned()
            .collect::<Vec<_>>();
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
                    expand_type_aliases(&value.substitute(&substitutions), &function.closure, span)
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
            environment.borrow_mut().define(
                parameter.name.clone(),
                argument,
                parameter.mutable,
                expected,
            );
        }
        self.function_depth += 1;
        let previous_expression_ids = std::mem::replace(
            &mut self.semantic_expression_ids,
            function.semantic_expression_ids.clone(),
        );
        let previous_typeck_results =
            std::mem::replace(&mut self.typeck_results, function.typeck_results.clone());
        let result = self.execute_statements(&function.body.statements, environment.clone());
        self.semantic_expression_ids = previous_expression_ids;
        self.typeck_results = previous_typeck_results;
        self.function_depth -= 1;
        let result = match result {
            Err(error) if error.message == TRY_RETURN_SIGNAL => {
                let mut value = self.pending_return.take().ok_or_else(|| {
                    RuntimeError::new("missing Result value for `?` return", span)
                })?;
                if let Some(return_type) = &function.return_type {
                    let expected = expand_type_aliases(
                        &return_type.substitute(&substitutions),
                        &function.closure,
                        span,
                    )?;
                    value = storage
                        .propagate_result_error(value, &expected)
                        .map_err(|message| RuntimeError::new(message, span))?;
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
                    let return_type = expand_type_aliases(
                        &return_type.substitute(&substitutions),
                        &function.closure,
                        span,
                    )?;
                    infer_type_from_value(&return_type, &value, &mut substitutions)
                        .map_err(|message| RuntimeError::new(message, span))?;
                }
                validate_generic_bounds(
                    &pending_return_bounds,
                    &substitutions,
                    None,
                    &function.closure,
                    span,
                )?;
                let expected = function
                    .return_type
                    .as_ref()
                    .map(|value| {
                        expand_type_aliases(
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
