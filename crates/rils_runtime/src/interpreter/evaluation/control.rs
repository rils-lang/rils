use super::super::*;

impl Interpreter {
    pub(super) fn evaluate_control(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        match expression {
            Expr::Call {
                callee,
                arguments,
                span,
            } => self.evaluate_call(callee, arguments, *span, environment, expression),
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => self.evaluate_if(condition, then_branch, else_branch.as_deref(), environment),
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => self.evaluate_if_let(
                pattern,
                value,
                then_branch,
                else_branch.as_deref(),
                environment,
            ),
            _ => self.evaluate_other_control(expression, environment),
        }
    }

    fn evaluate_call(
        &mut self,
        callee: &Expr,
        arguments: &[Expr],
        span: Span,
        environment: EnvironmentRef,
        expression: &Expr,
    ) -> Result<Value, RuntimeError> {
        let expected = self.constructor_type(expression, &environment)?;
        let callee_value = match self.evaluate_trait_call_member(
            callee,
            arguments,
            expected.as_ref(),
            &environment,
        )? {
            Some(value) => value,
            None => self.evaluate(callee, environment.clone())?,
        };
        let borrowed_format = match callee {
            Expr::Variable { name, .. } => rils_builtins::macro_function(name)
                .and_then(|item| item.entry)
                .and_then(|entry| entry.format),
            _ => None,
        };
        let arguments = arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                if borrowed_format.is_some_and(|format| index > format) {
                    self.borrowed_operand(argument, environment.clone())
                } else {
                    self.evaluate(argument, environment.clone())
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Expr::GenericPath {
            segments,
            owner_arguments,
            arguments: method_arguments,
            ..
        } = callee
            && let Some((member, owner)) = segments.split_last()
            && let Some(owner) =
                rils_frontend::standard_library::builtin_type_name(&owner.join("::"))
            && let Some(declaration) = rils_builtins::builtin(owner)
            && let Some(signature) =
                rils_frontend::standard_library::builtin_associated_function_signature(
                    owner, member,
                )
        {
            let mut substitutions = HashMap::new();
            if !owner_arguments.is_empty() {
                if declaration.type_parameters.len() != owner_arguments.len() {
                    return Err(RuntimeError::new(
                        format!(
                            "`{owner}` expects {} type arguments, found {}",
                            declaration.type_parameters.len(),
                            owner_arguments.len()
                        ),
                        span,
                    ));
                }
                for (name, ty) in declaration.type_parameters.iter().zip(owner_arguments) {
                    substitutions.insert((*name).to_owned(), ty.clone());
                }
            }
            if !method_arguments.is_empty() {
                let member_params = rils_builtins::builtin_member(owner, member)
                    .map_or(&[][..], |entry| entry.type_parameters);
                if member_params.len() != method_arguments.len() {
                    return Err(RuntimeError::new(
                        format!(
                            "`{owner}::{member}` expects {} type arguments, found {}",
                            member_params.len(),
                            method_arguments.len()
                        ),
                        span,
                    ));
                }
                for (name, ty) in member_params.iter().zip(method_arguments) {
                    substitutions.insert((*name).to_owned(), ty.clone());
                }
            }
            if let Some(parameters) = signature.parameters {
                for (expected, actual) in parameters.iter().zip(&arguments) {
                    let expected = expected.substitute(&substitutions);
                    let actual = Type::of_value(actual).unwrap_or(Type::Unknown);
                    if merge_types(&expected, &actual).is_none() {
                        return Err(RuntimeError::new(
                            format!("argument expects `{expected}`, found `{actual}`"),
                            span,
                        ));
                    }
                }
            }
        }
        if let Some(constructor) = callee_value.as_callable::<crate::value::VariantConstructor>() {
            return self.construct_tuple_variant(constructor, arguments, span, expected.as_ref());
        }
        self.call_owned_with_type(
            callee_value,
            arguments,
            span,
            environment,
            expected.as_ref(),
        )
    }

    fn evaluate_if(
        &mut self,
        condition: &Expr,
        then_branch: &Block,
        else_branch: Option<&Expr>,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let condition_value = self.evaluate(condition, environment.clone())?;
        if self.condition_value(&condition_value, condition.span())? {
            let flow = self.execute_block(then_branch, environment)?;
            self.flow_value(flow, then_branch.span)
        } else if let Some(else_branch) = else_branch {
            self.evaluate(else_branch, environment)
        } else {
            Ok(Value::from(rils_execution::value::native_unit()))
        }
    }

    pub(in crate::interpreter) fn pattern_is_simple_binding(
        &self,
        pattern: &crate::ast::Pattern,
    ) -> bool {
        self.semantic_pattern_ids
            .as_ref()
            .and_then(|ids| ids.get(pattern))
            .and_then(|id| self.typeck_results.as_ref()?.executable_pattern(id))
            .is_some_and(|resolved| {
                matches!(
                    resolved,
                    rils_frontend::semantic::ResolvedPattern::Binding(_)
                )
            })
    }

    pub(in crate::interpreter) fn try_match_pattern(
        &self,
        pattern: &crate::ast::Pattern,
        value: &Value,
        environment: &EnvironmentRef,
    ) -> Result<Option<Vec<(rils_frontend::semantic::ResolvedBinding, Value)>>, RuntimeError> {
        let resolved = self
            .semantic_pattern_ids
            .as_ref()
            .and_then(|ids| ids.get(pattern))
            .and_then(|id| self.typeck_results.as_ref()?.executable_pattern(id))
            .ok_or_else(|| RuntimeError::new("pattern has no resolved plan", pattern.span()))?;
        let alternatives = rils_execution::patterns::expand_binding_ors(resolved);
        let declarations = PatternDeclarations(environment);
        for alt in &alternatives {
            let matched = rils_execution::patterns::matches(&declarations, alt, value)
                .map_err(|error| RuntimeError::new(error, pattern.span()))?;
            if matched {
                let mut bindings = Vec::new();
                rils_execution::patterns::collect_bindings(
                    &declarations,
                    alt,
                    value,
                    &mut bindings,
                )
                .map_err(|error| RuntimeError::new(error, pattern.span()))?;
                return Ok(Some(bindings));
            }
        }
        Ok(None)
    }

    fn evaluate_if_let(
        &mut self,
        pattern: &crate::ast::Pattern,
        value: &Expr,
        then_branch: &Block,
        else_branch: Option<&Expr>,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let scrutinee = self.evaluate(value, environment.clone())?;
        if let Some(bindings) = self.try_match_pattern(pattern, &scrutinee, &environment)? {
            let branch_environment = Environment::child(environment);
            {
                let mut env = branch_environment.borrow_mut();
                for (binding, val) in bindings {
                    env.define(binding.name, val, binding.mutable, None);
                }
                record_pattern_def_spans(pattern, &mut env);
            }
            drop(scrutinee);
            let flow = self.execute_block(then_branch, branch_environment)?;
            if else_branch.is_none() {
                match flow {
                    Flow::Value(_) => Ok(Value::from(rils_execution::value::native_unit())),
                    other => self.flow_value(other, then_branch.span),
                }
            } else {
                self.flow_value(flow, then_branch.span)
            }
        } else {
            drop(scrutinee);
            if let Some(else_branch) = else_branch {
                self.evaluate(else_branch, environment)
            } else {
                Ok(Value::from(rils_execution::value::native_unit()))
            }
        }
    }

    fn evaluate_other_control(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        match expression {
            Expr::Try { operand, span } => {
                if self.function_depth == 0 {
                    return Err(RuntimeError::new(
                        "the `?` operator can only be used inside a function",
                        *span,
                    ));
                }
                let value = self.evaluate(operand, environment.clone())?;
                let (structs, enums) = environment.borrow().visible_type_definitions();
                let value = crate::value::sum::try_operand(value, &structs, &enums)
                    .map_err(|message| RuntimeError::new(message, *span))?;
                match value {
                    Ok(value) => Ok(value),
                    Err(error) => {
                        self.pending_return = Some(error);
                        Err(RuntimeError::new(TRY_RETURN_SIGNAL, *span))
                    }
                }
            }
            Expr::Call { .. } | Expr::If { .. } | Expr::IfLet { .. } => {
                unreachable!("call and if expressions use dedicated evaluators")
            }
            Expr::Match {
                value, arms, span, ..
            } => {
                let mut scrutinee = Some(self.evaluate(value, environment.clone())?);
                let mut scrutinee_slot: Option<crate::environment::StorageRef> = None;
                for arm in arms {
                    self.tick(arm.pattern.span())?;
                    let pattern = self
                        .semantic_pattern_ids
                        .as_ref()
                        .and_then(|ids| ids.get(&arm.pattern))
                        .and_then(|id| self.typeck_results.as_ref()?.executable_pattern(id))
                        .ok_or_else(|| {
                            RuntimeError::new(
                                "match arm has no resolved pattern",
                                arm.pattern.span(),
                            )
                        })?;
                    let alternatives = rils_execution::patterns::expand_binding_ors(pattern);
                    let declarations = PatternDeclarations(&environment);
                    for alt in &alternatives {
                        let matched = if let Some(slot) = &scrutinee_slot {
                            let guard_ref = Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(slot.clone(), false),
                            ));
                            rils_execution::patterns::matches(&declarations, alt, &guard_ref)
                        } else {
                            rils_execution::patterns::matches(
                                &declarations,
                                alt,
                                scrutinee.as_ref().expect("scrutinee present"),
                            )
                        }
                        .map_err(|error| RuntimeError::new(error, arm.pattern.span()))?;
                        if !matched {
                            continue;
                        }
                        if let Some(guard) = &arm.guard {
                            let passed = {
                                let guard_environment = Environment::child(environment.clone());
                                let mut guard_bindings = Vec::new();
                                let owned_scrutinee = scrutinee_slot.is_some()
                                    || scrutinee
                                        .as_ref()
                                        .is_some_and(|v| v.as_reference().is_none());
                                if owned_scrutinee {
                                    let slot = scrutinee_slot.get_or_insert_with(|| {
                                        let mut slot =
                                            crate::environment::StorageSlot::uninitialized(false);
                                        slot.initialize(scrutinee.take().expect("owned scrutinee"));
                                        Rc::new(RefCell::new(slot))
                                    });
                                    let scrutinee_ref = Value::from_reference(Rc::new(
                                        ReferenceValue::new_storage(slot.clone(), false),
                                    ));
                                    rils_execution::patterns::collect_bindings(
                                        &declarations,
                                        alt,
                                        &scrutinee_ref,
                                        &mut guard_bindings,
                                    )
                                    .map_err(|error| {
                                        RuntimeError::new(error, arm.pattern.span())
                                    })?;
                                    let mut env = guard_environment.borrow_mut();
                                    for (binding, val) in guard_bindings {
                                        let reference = val.as_reference().ok_or_else(|| {
                                            RuntimeError::new(
                                                "expected borrowed guard binding",
                                                arm.pattern.span(),
                                            )
                                        })?;
                                        env.define_guard_ref(binding.name, reference);
                                    }
                                } else {
                                    rils_execution::patterns::collect_bindings(
                                        &declarations,
                                        alt,
                                        scrutinee.as_ref().expect("borrowed scrutinee"),
                                        &mut guard_bindings,
                                    )
                                    .map_err(|error| {
                                        RuntimeError::new(error, arm.pattern.span())
                                    })?;
                                    let mut env = guard_environment.borrow_mut();
                                    for (binding, val) in guard_bindings {
                                        env.define(binding.name, val, false, None);
                                    }
                                }
                                let guard_value = self.evaluate(guard, guard_environment)?;
                                guard_value.get_cloned::<bool>().map_err(|_| {
                                    RuntimeError::new(
                                        "match guard must evaluate to `bool`",
                                        guard.span(),
                                    )
                                })?
                            };
                            if !passed {
                                continue;
                            }
                        }
                        let final_scrutinee = if let Some(slot) = scrutinee_slot.take() {
                            slot.borrow_mut().take().map_err(|_| {
                                RuntimeError::new(
                                    "match scrutinee was moved before arm body",
                                    arm.pattern.span(),
                                )
                            })?
                        } else {
                            scrutinee.take().expect("scrutinee present")
                        };
                        let mut bindings = Vec::new();
                        rils_execution::patterns::collect_bindings(
                            &declarations,
                            alt,
                            &final_scrutinee,
                            &mut bindings,
                        )
                        .map_err(|error| RuntimeError::new(error, arm.pattern.span()))?;
                        let branch_environment = Environment::child(environment.clone());
                        {
                            let mut env = branch_environment.borrow_mut();
                            for (binding, value) in bindings {
                                env.define(binding.name, value, binding.mutable, None);
                            }
                            record_pattern_def_spans(&arm.pattern, &mut env);
                        }
                        let result = self.evaluate(&arm.expression, branch_environment)?;
                        return Ok(result);
                    }
                }
                let unmatched = if let Some(slot) = scrutinee_slot {
                    slot.borrow()
                        .read()
                        .unwrap_or_else(|_| Value::Native(crate::value::native_unit()))
                } else {
                    scrutinee.unwrap_or_else(|| Value::Native(crate::value::native_unit()))
                };
                Err(RuntimeError::new(
                    format!("non-exhaustive match for value `{unmatched}`"),
                    *span,
                ))
            }
            Expr::Block(block) => {
                let flow = self.execute_block(block, environment)?;
                self.flow_value(flow, block.span)
            }
            _ => unreachable!("control evaluator received a non-control expression"),
        }
    }
}

pub(in crate::interpreter) fn record_pattern_def_spans(
    pattern: &crate::ast::Pattern,
    env: &mut Environment,
) {
    match pattern {
        crate::ast::Pattern::Binding { name, span, .. } => env.record_def_span(*span, name),
        crate::ast::Pattern::At {
            name,
            name_span,
            pattern,
            ..
        } => {
            env.record_def_span(*name_span, name);
            record_pattern_def_spans(pattern, env);
        }
        crate::ast::Pattern::Or { patterns, .. } => {
            for alt in patterns {
                record_pattern_def_spans(alt, env);
            }
        }
        crate::ast::Pattern::Tuple { elements, .. }
        | crate::ast::Pattern::Array { elements, .. } => {
            for element in elements {
                record_pattern_def_spans(element, env);
            }
        }
        crate::ast::Pattern::TupleVariant { fields, .. } => {
            for field in fields {
                record_pattern_def_spans(field, env);
            }
        }
        crate::ast::Pattern::Record { fields, .. } => {
            for (_, field) in fields {
                record_pattern_def_spans(field, env);
            }
        }
        crate::ast::Pattern::Wildcard { .. }
        | crate::ast::Pattern::Rest { .. }
        | crate::ast::Pattern::Literal { .. }
        | crate::ast::Pattern::Path { .. } => {}
    }
}
