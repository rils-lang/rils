use super::*;

mod bound_members;
mod contextual_callable;
pub(super) mod control;
mod member;
mod values;

impl Interpreter {
    pub(super) fn execute_block(
        &mut self,
        block: &Block,
        parent: EnvironmentRef,
    ) -> Result<Flow, RuntimeError> {
        let flow = self.execute_statements(&block.statements, Environment::child(parent))?;
        Ok(flow)
    }

    pub(super) fn evaluate(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        // Expressions can enter native bridges before the next script-call guard.
        // Check before allocating the evaluation frame, not just at user calls.
        stack::grow(|| self.evaluate_inner(expression, environment))
    }

    fn evaluate_inner(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        self.tick(expression.span())?;
        if let Some(mutable) = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(expression))
            .and_then(|id| self.typeck_results.as_ref()?.implicit_reborrow(id))
        {
            if self.is_storage_place_root(expression, &environment) {
                return self
                    .resolve_deref_operand(
                        expression,
                        &environment,
                        expression.span(),
                        false,
                        mutable,
                    )?
                    .borrow(mutable, expression.span());
            }
            let value = self.evaluate_raw(expression, environment)?;
            if let Some(reference) = value.as_reference() {
                let reborrowed = reference
                    .reborrow(mutable)
                    .map_err(|message| RuntimeError::new(message, expression.span()))?;
                return Ok(Value::from_reference(Rc::new(reborrowed)));
            }
            return Ok(value);
        }
        self.evaluate_raw(expression, environment)
    }

    fn is_storage_place_root(&self, expression: &Expr, environment: &EnvironmentRef) -> bool {
        let mut current = expression;
        loop {
            match current {
                Expr::Member { object, .. } | Expr::Index { object, .. } => current = object,
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => current = operand,
                Expr::Variable { name, .. } => {
                    let env = environment.borrow();
                    return env.slot(name).is_some() || env.guard_ref(name).is_some();
                }
                Expr::Path { segments, .. } => {
                    return environment
                        .borrow()
                        .data_owner(&segments.join("::"))
                        .is_some();
                }
                _ => return false,
            }
        }
    }

    fn evaluate_raw(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        let constructs_storage = matches!(
            expression,
            Expr::Call { .. }
                | Expr::Path { .. }
                | Expr::GenericPath { .. }
                | Expr::RecordLiteral { .. }
                | Expr::Tuple { .. }
                | Expr::Array { .. }
                | Expr::If { .. }
                | Expr::IfLet { .. }
                | Expr::Match { .. }
                | Expr::Block(_)
        );
        let storage_environment = constructs_storage.then(|| environment.clone());
        let constructor_environment = environment.clone();
        let value = match expression {
            Expr::Call { .. }
            | Expr::If { .. }
            | Expr::IfLet { .. }
            | Expr::Match { .. }
            | Expr::Block(_)
            | Expr::Try { .. } => self.evaluate_control(expression, environment),
            _ => self.evaluate_non_control(expression, environment),
        }?;
        let value =
            self.materialize_unit_constructor(value, expression, &constructor_environment)?;
        let value = self.contextual_callable(value, expression, &constructor_environment)?;
        if let Some(environment) = storage_environment
            && self.pending_return.is_none()
            && self.pending_loop_flow.is_none()
            && let Some(inferred) = self
                .semantic_expression_ids
                .as_ref()
                .and_then(|ids| ids.get(expression))
                .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
        {
            let expected = expand_resolved_type(
                &inferred.substitute(&environment.borrow().type_bindings()),
                &environment,
                expression.span(),
            )?;
            if rils_frontend::semantic::requires_storage_declaration(&expected) {
                let context = crate::runtime_builtins::NativeOwnedContext::from_environment(
                    &environment.borrow(),
                );
                return context
                    .storage()
                    .apply_declared(value, &expected)
                    .map_err(|message| RuntimeError::new(message, expression.span()));
            }
        }
        Ok(value)
    }

    fn evaluate_non_control(
        &mut self,
        expression: &Expr,
        environment: EnvironmentRef,
    ) -> Result<Value, RuntimeError> {
        match expression {
            Expr::Literal { value, .. } => {
                let inferred = self
                    .semantic_expression_ids
                    .as_ref()
                    .and_then(|ids| ids.get(expression))
                    .and_then(|id| self.typeck_results.as_ref()?.expression_type(id));
                let value =
                    rils_frontend::concretize_numeric_literal(value, inferred, expression.span())
                        .map_err(|error| RuntimeError::new(error.message, error.span))?;
                Ok(match &value {
                    Literal::Unit => Value::from(rils_execution::value::native_unit()),
                    Literal::Bool(value) => Value::from(rils_execution::value::native_bool(*value)),
                    Literal::I8(value) => Value::from(crate::numeric::native_i8(*value)),
                    Literal::I16(value) => Value::from(crate::numeric::native_i16(*value)),
                    Literal::I32(value) => Value::from(crate::numeric::native_i32(*value)),
                    Literal::I64(value) => Value::from(crate::numeric::native_i64(*value)),
                    Literal::I128(value) => Value::from(crate::numeric::native_i128(*value)),
                    Literal::Isize(value) => Value::from(crate::numeric::native_isize(*value)),
                    Literal::U8(value) => Value::from(crate::numeric::native_u8(*value)),
                    Literal::U16(value) => Value::from(crate::numeric::native_u16(*value)),
                    Literal::U32(value) => Value::from(crate::numeric::native_u32(*value)),
                    Literal::U64(value) => Value::from(crate::numeric::native_u64(*value)),
                    Literal::U128(value) => Value::from(crate::numeric::native_u128(*value)),
                    Literal::Usize(value) => Value::from(crate::numeric::native_usize(*value)),
                    Literal::F32(value) => Value::from(rils_execution::value::native_f32(*value)),
                    Literal::F64(value) => Value::from(rils_execution::value::native_f64(*value)),
                    Literal::Char(value) => Value::from(rils_execution::value::native_char(*value)),
                    Literal::Integer(value) => Value::from(crate::numeric::native_i32(
                        i32::try_from(*value).map_err(|_| {
                            RuntimeError::new(
                                "integer literal is outside the inferred i32 range",
                                expression.span(),
                            )
                        })?,
                    )),
                    Literal::Float(value) => Value::from(rils_execution::value::native_f64(*value)),
                    Literal::String(value) => Value::from_static_str(value.as_str()),
                })
            }
            Expr::Tuple { .. } | Expr::Array { .. } => {
                self.evaluate_sequence(expression, environment)
            }
            Expr::Try { .. } => self.evaluate_control(expression, environment),
            Expr::Variable { name, span } => take_variable(&environment, name, *span),
            Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. } => {
                let concrete_owner = if let Expr::GenericPath {
                    owner_arguments, ..
                } = expression
                    && !owner_arguments.is_empty()
                    && let Some((member, owner)) = segments.split_last()
                    && !owner.is_empty()
                {
                    let raw_owner = Type::Named {
                        name: owner.join("::"),
                        arguments: owner_arguments.clone(),
                    };
                    if let Some(path) = environment.borrow().inaccessible_type(&raw_owner) {
                        return Err(RuntimeError::new(
                            format!("type path `{path}` is private"),
                            *span,
                        ));
                    }
                    let target = environment.borrow().resolve_declaration_type(&raw_owner);
                    let declared_owner = matches!(&target, Type::Named { name, .. }
                        if environment.borrow().is_declared_type(name))
                        || rils_frontend::standard_library::builtin_type_arguments(&target)
                            .is_some();
                    declared_owner.then_some((target, member))
                } else {
                    None
                };
                let value = if let Some((target, member)) = concrete_owner.as_ref() {
                    super::call::path::resolve_bound_type_path(target, member, &environment, *span)?
                } else {
                    self.resolve_path(segments, &environment, *span)?
                };
                if let Expr::GenericPath {
                    owner_arguments,
                    arguments,
                    ..
                } = expression
                    && let Some(function) = value.as_callable::<UserFunction>()
                {
                    let owner_target = match concrete_owner {
                        Some((target, _)) => Some(target),
                        None if !owner_arguments.is_empty() => {
                            let (_, owner) = segments.split_last().expect("generic path owner");
                            Some(expand_source_type(
                                &Type::Named {
                                    name: owner.join("::"),
                                    arguments: owner_arguments.clone(),
                                },
                                &environment,
                                *span,
                            )?)
                        }
                        None => None,
                    };
                    return self.specialize_user_function(
                        function,
                        owner_target.as_ref(),
                        arguments,
                        &environment,
                        *span,
                    );
                }
                Ok(value)
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                span,
            } => self.resolve_qualified_path(
                target,
                trait_name,
                trait_arguments,
                member,
                &environment,
                *span,
            ),
            Expr::Member {
                object,
                name,
                arguments,
                span,
            } => {
                let field = self.field_access(expression, name);
                let value = if field.declared.is_some() {
                    let owner = self.value_place(object, &environment, *span)?;
                    let owner = self.peel_place_deref_traits(
                        owner,
                        false,
                        |ty| {
                            let env = environment.borrow();
                            let decls = env.declaration_types();
                            !decls.has_direct_field(ty, name) && decls.deref_step(ty).is_some()
                        },
                        &environment,
                        *span,
                    )?;
                    self.read_field(owner, &field, &environment, *span)?
                } else {
                    self.evaluate_member(object, &field, *span, environment.clone())?
                };
                if !arguments.is_empty()
                    && let Some(bound) = value.as_callable::<crate::value::BoundMethod>()
                {
                    let specialized = self.specialize_user_function(
                        bound.function.clone(),
                        None,
                        arguments,
                        &environment,
                        *span,
                    )?;
                    let function = specialized
                        .into_callable::<UserFunction>()
                        .expect("specialized user function");
                    return Ok(Value::from_callable(Rc::new(BoundMethod {
                        receiver: bound.receiver.clone(),
                        function,
                    })));
                }
                Ok(value)
            }
            Expr::Index { span, .. } => {
                let place = self.value_place(expression, &environment, *span)?;
                place.read(*span)
            }
            Expr::RecordLiteral { path, fields, span } => {
                let mut values = HashMap::new();
                for field in fields {
                    values.insert(
                        field.name.clone(),
                        self.evaluate(&field.value, environment.clone())?,
                    );
                }
                let expected = self.constructor_type(expression, &environment)?;
                self.construct_record(path, values, expected.as_ref(), *span, &environment)
            }
            Expr::Assign {
                target,
                value,
                span,
            } => {
                let value = self.evaluate(value, environment.clone())?;
                let place = self.resolve_place_for_write(target, &environment, *span)?;
                place.assign(value, *span)?;
                Ok(Value::from(rils_execution::value::native_unit()))
            }
            Expr::Borrow {
                mutable,
                target,
                span,
            } => self
                .resolve_place_with_mutability(target, &environment, *span, !*mutable, *mutable)?
                .borrow(*mutable, *span),
            Expr::Unary {
                operator,
                operand,
                span,
            } => {
                if *operator == UnaryOp::Dereference {
                    return self
                        .resolve_place_with_mutability(
                            expression,
                            &environment,
                            *span,
                            true,
                            false,
                        )?
                        .read(*span);
                }
                let value = self.evaluate(operand, environment.clone())?;
                self.unary(*operator, value, *span, environment)
            }
            Expr::Cast {
                operand,
                target,
                span,
            } => {
                let value = self.evaluate(operand, environment)?;
                let Type::Integer(target) = target else {
                    return Err(RuntimeError::new(
                        "`as` currently supports concrete integer target types only",
                        *span,
                    ));
                };
                crate::numeric::cast_integer(value, *target)
                    .map_err(|message| RuntimeError::new(message, *span))
            }
            Expr::Binary {
                left,
                operator,
                right,
                span,
            } => {
                if rils_builtins::comparison_contract(*operator).is_some() {
                    let numeric = self
                        .semantic_expression_ids
                        .as_ref()
                        .and_then(|ids| ids.get(left))
                        .and_then(|id| self.typeck_results.as_ref()?.expression_type(id))
                        .is_some_and(|left_type| {
                            left_type.is_numeric()
                                && self
                                    .semantic_expression_ids
                                    .as_ref()
                                    .and_then(|ids| ids.get(right))
                                    .and_then(|id| {
                                        self.typeck_results.as_ref()?.expression_type(id)
                                    })
                                    == Some(left_type)
                        });
                    if numeric {
                        let left = self.evaluate(left, environment.clone())?;
                        let right = self.evaluate(right, environment)?;
                        return self.binary(left, *operator, right, *span);
                    }
                    let left = self.borrowed_operand(left, environment.clone())?;
                    let right = self.borrowed_operand(right, environment.clone())?;
                    let declarations =
                        crate::runtime_builtins::NativeOwnedContext::from_environment(
                            &environment.borrow(),
                        );
                    let mut callback =
                        |receiver: &Value,
                         trait_name: &Type,
                         method: &str,
                         arguments: Vec<Value>| {
                            self.invoke_context_trait(
                                receiver, trait_name, method, arguments, *span,
                            )
                        };
                    let result = crate::runtime_builtins::test_comparison(
                        &left,
                        *operator,
                        &right,
                        &declarations,
                        &mut callback,
                    )
                    .map_err(|error| match error {
                        crate::runtime_builtins::NativeCallError::Bridge(message) => {
                            RuntimeError::new(message, *span)
                        }
                        crate::runtime_builtins::NativeCallError::Callback(error) => error,
                    })?;
                    return Ok(Value::from(rils_execution::value::native_bool(result)));
                }
                let left = self.evaluate(left, environment.clone())?;
                let right = self.evaluate(right, environment.clone())?;
                let is_shift = matches!(operator, BinaryOp::ShiftLeft | BinaryOp::ShiftRight);
                if let Some((trait_name, method)) =
                    rils_builtins::binary_operator_contract(*operator)
                    && !Type::of_value(&left).is_some_and(|ty| {
                        ty.is_numeric()
                            && Type::of_value(&right).as_ref() == Some(&ty)
                            && (!is_shift
                                || ty == Type::Integer(rils_frontend::types::IntegerType::U32))
                    })
                    && let Some(rhs) = Type::of_value(&right)
                {
                    let trait_instance = Type::Named {
                        name: trait_name.into(),
                        arguments: vec![rhs],
                    };
                    return self
                        .invoke_owned_trait(
                            left,
                            &trait_instance,
                            method,
                            vec![right],
                            *span,
                            environment,
                        )?
                        .ok_or_else(|| {
                            RuntimeError::new(
                                format!("no applicable `{trait_instance}` implementation"),
                                *span,
                            )
                        });
                }
                self.binary(left, *operator, right, *span)
            }
            Expr::Logical {
                left,
                operator,
                right,
                ..
            } => {
                let left_span = left.span();
                let left = self.evaluate(left, environment.clone())?;
                match operator {
                    LogicalOp::And if !self.condition_value(&left, left_span)? => Ok(left),
                    LogicalOp::Or if self.condition_value(&left, left_span)? => Ok(left),
                    _ => self.evaluate(right, environment),
                }
            }
            Expr::Range { start, end, span } => {
                let start = self.evaluate(start, environment.clone())?;
                let end = self.evaluate(end, environment)?;
                rils_execution::runtime_builtins::NativeOwnedContext::default()
                    .syntax_constructor("range", vec![start, end])
                    .map_err(|message| RuntimeError::new(message, *span))
            }
            Expr::Closure { .. } => self.evaluate_closure(expression, environment),
            Expr::Call { .. }
            | Expr::If { .. }
            | Expr::IfLet { .. }
            | Expr::Match { .. }
            | Expr::Block(_) => self.evaluate_control(expression, environment),
        }
    }

    pub(super) fn flow_value(&mut self, flow: Flow, span: Span) -> Result<Value, RuntimeError> {
        match flow {
            Flow::Value(value) => Ok(value),
            Flow::Return(value) => {
                self.pending_return = Some(value);
                Err(RuntimeError::new(CONTROL_FLOW_SIGNAL, span))
            }
            flow @ (Flow::Break(_) | Flow::Continue) => {
                self.pending_loop_flow = Some(flow);
                Err(RuntimeError::new(CONTROL_FLOW_SIGNAL, span))
            }
        }
    }

    fn reference_variable(
        &self,
        name: &str,
        mutable: bool,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let slot = environment
            .borrow()
            .slot(name)
            .ok_or_else(|| RuntimeError::new(format!("undefined variable `{name}`"), span))?;
        {
            let storage = slot.borrow();
            let partially_moved = storage
                .with_value(|value| Ok(value.is_partially_moved()))
                .map_err(|_| {
                    RuntimeError::new(format!("cannot reference moved value `{name}`"), span)
                })?;
            if partially_moved {
                return Err(RuntimeError::new(
                    format!("cannot reference partially moved value `{name}`"),
                    span,
                ));
            }
            if mutable && !storage.is_mutable() {
                return Err(RuntimeError::new(
                    format!("cannot mutably reference immutable variable `{name}`"),
                    span,
                ));
            }
        }
        Ok(Value::from_reference(Rc::new(ReferenceValue::new_storage(
            slot, mutable,
        ))))
    }
}

pub(super) fn take_variable(
    environment: &EnvironmentRef,
    name: &str,
    span: Span,
) -> Result<Value, RuntimeError> {
    if let Some(reference) = environment.borrow().guard_ref(name) {
        return reference
            .read()
            .map_err(|message| RuntimeError::new(message, span));
    }
    environment.borrow().take(name).map_err(|error| {
        let message = match error {
            AccessError::Undefined => format!("undefined variable `{name}`"),
            AccessError::Uninitialized => {
                format!("module binding `{name}` was read before initialization")
            }
            AccessError::Moved => format!("use of moved value `{name}`"),
            AccessError::StaticMove => {
                format!("cannot move a non-Copy value out of static `{name}`")
            }
            AccessError::Borrowed => format!("cannot move `{name}` while it is referenced"),
            AccessError::PartiallyMoved => format!("use of partially moved value `{name}`"),
        };
        RuntimeError::new(message, span)
    })
}

pub(super) fn assignment_error(error: AssignError, subject: &str, span: Span) -> RuntimeError {
    match error {
        AssignError::Undefined => {
            RuntimeError::new(format!("undefined variable `{subject}`"), span)
        }
        AssignError::Immutable if subject == "reference" => {
            RuntimeError::new("cannot assign through immutable reference", span)
        }
        AssignError::Immutable => RuntimeError::new(
            format!("cannot assign to immutable variable `{subject}`"),
            span,
        ),
        AssignError::TypeMismatch(expected) => RuntimeError::new(
            format!("cannot assign a value incompatible with `{subject}` of type {expected}"),
            span,
        ),
        AssignError::OptionRequiresAnnotation => RuntimeError::new(
            format!(
                "cannot assign Option to untyped variable `{subject}`; declare it as `Option<T>`"
            ),
            span,
        ),
        AssignError::ReferenceEscape => {
            RuntimeError::new("reference cannot escape its local scope", span)
        }
        AssignError::BorrowedTarget => RuntimeError::new(
            format!("cannot replace `{subject}` while one of its fields is referenced"),
            span,
        ),
    }
}
