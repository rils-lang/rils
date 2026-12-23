use super::*;
use crate::ast::BinaryOp;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn expression(
        &mut self,
        expression: &'a Expr,
    ) -> Result<HirExpression, CompileError> {
        if let Some(mutable) = self
            .expression_id(expression)
            .ok()
            .and_then(|id| self.typeck_results.implicit_reborrow(id))
        {
            if self.is_local_place_root(expression) {
                let mut place = self.place(expression)?;
                place.projections.push(HirProjection::Deref);
                return Ok(HirExpression::BorrowPlace {
                    place,
                    mutable,
                    span: expression.span(),
                });
            }
            let inner = self.expression_raw(expression)?;
            return Ok(HirExpression::Reborrow {
                reference: Box::new(inner),
                mutable,
                span: expression.span(),
            });
        }
        self.expression_raw(expression)
    }

    fn expression_raw(&mut self, expression: &'a Expr) -> Result<HirExpression, CompileError> {
        let mut value = self.expression_value(expression)?;
        if let (
            HirExpression::CallNative { symbol, .. },
            Expr::Call {
                callee, arguments, ..
            },
        ) = (&value, expression)
        {
            let mut inputs = Vec::new();
            if let Expr::Member { object, .. } = callee.as_ref() {
                inputs.push(object.as_ref());
            }
            inputs.extend(arguments.iter());
            self.remember_callbacks(symbol, &inputs, expression.span())?;
        }
        if let HirExpression::CallNative {
            symbol,
            return_type,
            ..
        } = &mut value
        {
            if rils_builtins::requires_native_callback(symbol) {
                let expected = self
                    .expression_type(expression)
                    .map(|ty| self.resolved_signature_type(&ty))
                    .filter(Type::is_type_witness)
                    .ok_or_else(|| {
                        CompileError::new(
                            "cannot infer the complete native callback result type",
                            expression.span(),
                        )
                    })?;
                *return_type = expected;
            } else if let Some(expected) = self
                .expression_type(expression)
                .map(|ty| self.resolved_signature_type(&ty))
                .filter(Type::is_type_witness)
            {
                *return_type = expected;
            } else if !return_type.is_concrete_type() {
                *return_type = self.resolve_native_return_type(symbol, Some(expression));
            }
        }
        Ok(value)
    }

    fn expression_value(&mut self, expression: &'a Expr) -> Result<HirExpression, CompileError> {
        let expression_id = self.expression_id(expression)?;
        if matches!(
            expression,
            Expr::Variable { .. } | Expr::Path { .. } | Expr::GenericPath { .. }
        ) {
            match self.typeck_results.resolved_call(expression_id) {
                Some(rils_frontend::ResolvedCall::Native {
                    symbol,
                    receiver: None,
                }) => {
                    return self.native_function_value(symbol, expression);
                }
                Some(rils_frontend::ResolvedCall::Import {
                    name,
                    signature,
                    capability,
                }) => {
                    return self.import_function_value(name, signature, capability, expression);
                }
                Some(rils_frontend::ResolvedCall::Host { path }) => {
                    return self.host_function_value(path, expression);
                }
                _ => {}
            }
        }
        if matches!(
            self.typeck_results.resolved_call(expression_id),
            Some(rils_frontend::ResolvedCall::SumConstructor { name: "None" })
        ) {
            return Ok(HirExpression::OptionNone {
                item_type: self.option_item_type(expression)?,
                span: expression.span(),
            });
        }
        match expression {
            Expr::Literal { value, span } => Ok(HirExpression::Literal {
                value: lower_expression_literal(
                    value,
                    self.typeck_results
                        .expression_type(expression_id)
                        .unwrap_or(&Type::Unknown),
                    *span,
                )?,
                span: *span,
            }),
            Expr::Variable { name, span } => {
                if let Some(binding) = self.lookup_binding(name) {
                    match binding {
                        ScopedBinding::Local(local) => {
                            Ok(HirExpression::Local { local, span: *span })
                        }
                        ScopedBinding::GuardRef(local) => Ok(HirExpression::Place {
                            place: HirPlace {
                                local,
                                projections: vec![HirProjection::Deref],
                            },
                            span: *span,
                        }),
                        ScopedBinding::DirectFunction(function) => Ok(HirExpression::Function {
                            function,
                            span: *span,
                        }),
                        ScopedBinding::GenericTemplate(template) => {
                            self.local_generic_value(&template, expression)
                        }
                    }
                } else if let Some(local) = self.module_local(*span) {
                    Ok(HirExpression::Local { local, span: *span })
                } else if let Some(callable) = self.resolved_value(expression_id) {
                    self.function_value(callable.function, expression)
                } else if self
                    .imported_variant_path(std::slice::from_ref(name))
                    .is_some()
                {
                    self.path_expression(
                        expression,
                        expression_id,
                        std::slice::from_ref(name),
                        *span,
                    )
                } else {
                    Err(CompileError::unsupported(
                        format!("bytecode backend cannot resolve non-local value `{name}`"),
                        *span,
                    ))
                }
            }
            Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. } => {
                self.path_expression(expression, expression_id, segments, *span)
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                span,
                ..
            } => {
                if let Some(method) = self.resolved_value(expression_id) {
                    return self.function_value(method.function, expression);
                }
                if let Some(value) = self.builtin_impl_value(expression)? {
                    return Ok(value);
                }
                let target = self.signature_type(target);
                let required = self.signature_type(&Type::Named {
                    name: trait_name.clone(),
                    arguments: trait_arguments.clone(),
                });
                if let Type::Named { name, .. } = &required
                    && !self.declaration_types.is_declared_type(name)
                    && let Some(trait_name) =
                        rils_frontend::standard_library::builtin_trait_name(name)
                    && let Some(declaration) = rils_builtins::builtin_member(trait_name, member)
                    && declaration.native_bridge
                    && (rils_frontend::standard_library::builtin_owner_name(&target).is_some()
                        || !matches!(&target, Type::Named { .. }))
                    && !matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
                    && self.declaration_types.trait_obligation(&target, &required)
                        == rils_frontend::semantic::TraitObligation::Satisfied
                    && let Some(symbol) = declaration.native_symbol
                {
                    return self.native_function_value(symbol, expression);
                }
                Err(CompileError::unsupported(
                    "semantic analysis did not resolve UFCS function value",
                    *span,
                ))
            }
            Expr::Member {
                object, name, span, ..
            } if self.resolved_value(expression_id).is_some() => {
                let method = self
                    .resolved_value(expression_id)
                    .expect("guarded method value");
                let receiver = method.receiver.ok_or_else(|| {
                    CompileError::unsupported(
                        format!("associated function `{name}` cannot be bound to a receiver"),
                        *span,
                    )
                })?;
                Ok(HirExpression::BindMethod {
                    function: self.instantiate_bound_method(method, object, expression, &[])?,
                    receiver: Box::new(self.source_method_receiver(object, name, receiver)?),
                    span: *span,
                })
            }
            Expr::Index { .. } | Expr::Member { .. } => {
                if let Expr::Index { .. } = expression
                    && let Some(Type::Slice(_)) = self.expression_type(expression)
                {
                    return Err(CompileError::unsupported(
                        "cannot use unsized slice value directly; borrow it with `&` or `&mut`",
                        expression.span(),
                    ));
                }
                if let Some(value) = self.builtin_impl_value(expression)? {
                    return Ok(value);
                }
                if self.contains_deref_trait(expression) {
                    let (target_ref, target_ty) = self.lower_place_to_ref(expression, false)?;
                    return Ok(HirExpression::Unary {
                        operator: UnaryOp::Dereference,
                        operand: Box::new(target_ref),
                        numeric: None,
                        result_type: target_ty,
                        span: expression.span(),
                    });
                }
                self.projected_operand(expression, None)
            }
            Expr::Assign {
                target,
                value,
                span,
            } => match target.as_ref() {
                Expr::Variable { .. } | Expr::Path { .. } => {
                    let local = self.place(target)?.local;
                    if !self.mutable[local] {
                        return Err(CompileError::unsupported(
                            "cannot assign to immutable local",
                            *span,
                        ));
                    }
                    Ok(HirExpression::Assign {
                        local,
                        value: Box::new(self.expression(value)?),
                        span: *span,
                    })
                }
                Expr::Index { .. } | Expr::Member { .. } => {
                    if self.contains_deref_trait(target) {
                        let (target_ref, _) = self.lower_place_to_ref(target, true)?;
                        Ok(HirExpression::AssignDereference {
                            reference: Box::new(target_ref),
                            value: Box::new(self.expression(value)?),
                            span: *span,
                        })
                    } else {
                        Ok(HirExpression::AssignPlace {
                            place: self.place(target)?,
                            value: Box::new(self.expression(value)?),
                            span: *span,
                        })
                    }
                }
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => {
                    if self.contains_deref_trait(target) {
                        let (target_ref, _) = self.lower_place_to_ref(target, true)?;
                        Ok(HirExpression::AssignDereference {
                            reference: Box::new(target_ref),
                            value: Box::new(self.expression(value)?),
                            span: *span,
                        })
                    } else if self.is_local_place_root(target) {
                        Ok(HirExpression::AssignPlace {
                            place: self.place(target)?,
                            value: Box::new(self.expression(value)?),
                            span: *span,
                        })
                    } else {
                        Ok(HirExpression::AssignDereference {
                            reference: Box::new(self.expression(operand)?),
                            value: Box::new(self.expression(value)?),
                            span: *span,
                        })
                    }
                }
                _ => Err(CompileError::unsupported(
                    "assignment place is not supported by the bytecode backend yet",
                    *span,
                )),
            },
            Expr::Unary {
                operator,
                operand,
                span,
            } => {
                if *operator == UnaryOp::Dereference && self.contains_deref_trait(expression) {
                    let (target_ref, target_ty) = self.lower_place_to_ref(expression, false)?;
                    return Ok(HirExpression::Unary {
                        operator: UnaryOp::Dereference,
                        operand: Box::new(target_ref),
                        numeric: None,
                        result_type: target_ty,
                        span: *span,
                    });
                }
                if *operator == UnaryOp::Dereference && self.is_local_place_root(expression) {
                    return Ok(HirExpression::Place {
                        place: self.place(expression)?,
                        span: *span,
                    });
                }
                let operand_type = self.expression_type(operand);
                let numeric = match (*operator, &operand_type) {
                    (UnaryOp::Negate, Some(Type::Integer(integer))) if integer.is_signed() => {
                        Some(NumericUnaryKind::Integer(*integer))
                    }
                    (UnaryOp::Negate, Some(Type::Float(float))) => {
                        Some(NumericUnaryKind::Float(*float))
                    }
                    (UnaryOp::Not, Some(Type::Bool)) => Some(NumericUnaryKind::Bool),
                    (UnaryOp::Not, Some(Type::Integer(integer))) => {
                        Some(NumericUnaryKind::Integer(*integer))
                    }
                    _ => None,
                };
                let result_type = self
                    .expression_type(expression)
                    .filter(Type::is_concrete_type)
                    .or_else(|| match (*operator, &operand_type) {
                        (UnaryOp::Dereference, Some(Type::Reference { inner, .. })) => {
                            Some((**inner).clone())
                        }
                        _ if numeric.is_some() => operand_type.clone(),
                        _ => None,
                    })
                    .unwrap_or(Type::Unit);
                Ok(HirExpression::Unary {
                    operator: *operator,
                    operand: Box::new(self.expression(operand)?),
                    numeric,
                    result_type,
                    span: *span,
                })
            }
            Expr::Cast {
                operand,
                target,
                span,
            } => {
                let resolved_target = self.signature_type(target);
                let crate::types::Type::Integer(target) = resolved_target else {
                    return Err(CompileError::unsupported(
                        "`as` currently supports concrete integer target types only",
                        *span,
                    ));
                };
                let from = match self.expression_type(operand) {
                    Some(Type::Integer(integer)) => integer,
                    _ => target,
                };
                Ok(HirExpression::Cast {
                    operand: Box::new(self.expression(operand)?),
                    from,
                    target,
                    span: *span,
                })
            }
            Expr::Borrow {
                mutable,
                target,
                span,
            } => {
                if let Expr::Index { object, index, .. } = target.as_ref()
                    && let Some(Type::Slice(element)) = self.expression_type(target)
                {
                    let receiver = self.slice_index_receiver(object, *mutable)?;
                    let range = self.expression(index)?;
                    let symbol = if *mutable {
                        "core::slice::slice::slice_mut"
                    } else {
                        "core::slice::slice::slice"
                    };
                    let return_type = Type::Reference {
                        mutable: *mutable,
                        inner: Box::new(Type::Slice(element)),
                    };
                    return Ok(HirExpression::CallNative {
                        symbol: symbol.to_owned(),
                        return_type,
                        arguments: vec![receiver, range],
                        span: *span,
                    });
                }
                if self.contains_deref_trait(target) {
                    let (target_ref, _) = self.lower_place_to_ref(target, *mutable)?;
                    return Ok(target_ref);
                }
                match target.as_ref() {
                    Expr::Variable { name, .. } => {
                        if self.value_local(name, *span).is_some() {
                            let place = self.place(target)?;
                            if place.projections.is_empty() {
                                Ok(HirExpression::BorrowLocal {
                                    local: place.local,
                                    mutable: *mutable,
                                    span: *span,
                                })
                            } else {
                                Ok(HirExpression::BorrowPlace {
                                    place,
                                    mutable: *mutable,
                                    span: *span,
                                })
                            }
                        } else if !*mutable {
                            Ok(HirExpression::BorrowTemporary {
                                value: Box::new(self.expression(target)?),
                                mutable: false,
                                span: *span,
                            })
                        } else {
                            let place = self.place(target)?;
                            Ok(HirExpression::BorrowPlace {
                                place,
                                mutable: *mutable,
                                span: *span,
                            })
                        }
                    }
                    Expr::Path { segments, .. } => {
                        if self.data_path_local(segments, *span) {
                            let place = self.place(target)?;
                            if place.projections.is_empty() {
                                Ok(HirExpression::BorrowLocal {
                                    local: place.local,
                                    mutable: *mutable,
                                    span: *span,
                                })
                            } else {
                                Ok(HirExpression::BorrowPlace {
                                    place,
                                    mutable: *mutable,
                                    span: *span,
                                })
                            }
                        } else if !*mutable {
                            Ok(HirExpression::BorrowTemporary {
                                value: Box::new(self.expression(target)?),
                                mutable: false,
                                span: *span,
                            })
                        } else {
                            let place = self.place(target)?;
                            Ok(HirExpression::BorrowPlace {
                                place,
                                mutable: *mutable,
                                span: *span,
                            })
                        }
                    }
                    Expr::Index { .. } | Expr::Member { .. } => {
                        if self.is_local_place_root(target) || *mutable {
                            Ok(HirExpression::BorrowPlace {
                                place: self.place(target)?,
                                mutable: *mutable,
                                span: *span,
                            })
                        } else {
                            self.projected_operand(target, Some(false))
                        }
                    }
                    Expr::Unary {
                        operator: UnaryOp::Dereference,
                        operand,
                        ..
                    } => {
                        if self.is_local_place_root(target) {
                            Ok(HirExpression::BorrowPlace {
                                place: self.place(target)?,
                                mutable: *mutable,
                                span: *span,
                            })
                        } else {
                            Ok(HirExpression::Reborrow {
                                reference: Box::new(self.expression(operand)?),
                                mutable: *mutable,
                                span: *span,
                            })
                        }
                    }
                    _ if !*mutable => Ok(HirExpression::BorrowTemporary {
                        value: Box::new(self.expression(target)?),
                        mutable: false,
                        span: *span,
                    }),
                    _ => Err(CompileError::unsupported(
                        "borrow place is not supported by the bytecode backend yet",
                        *span,
                    )),
                }
            }
            Expr::Binary {
                left,
                operator,
                right,
                span,
            } => {
                if let Some((name, _)) = rils_builtins::comparison_contract(*operator)
                    .or_else(|| rils_builtins::binary_operator_contract(*operator))
                    && let (Some(target), Some(rhs)) =
                        (self.expression_type(left), self.expression_type(right))
                {
                    self.remember_trait_instance(
                        &target,
                        &Type::Named {
                            name: name.into(),
                            arguments: vec![rhs],
                        },
                    );
                }
                let is_shift = matches!(operator, BinaryOp::ShiftLeft | BinaryOp::ShiftRight);
                let is_bitwise_or_shift = is_shift
                    || matches!(
                        operator,
                        BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor
                    );
                let left_type = self.expression_type(left);
                let numeric = left_type
                    .as_ref()
                    .filter(|ty| {
                        ty.is_numeric() && self.expression_type(right).as_ref() == Some(*ty)
                    })
                    .and_then(|ty| match ty {
                        Type::Integer(integer)
                            if !is_shift || *integer == crate::types::IntegerType::U32 =>
                        {
                            Some(NumericBinaryKind::Integer(*integer))
                        }
                        Type::Float(float) if !is_bitwise_or_shift => {
                            Some(NumericBinaryKind::Float(*float))
                        }
                        _ => None,
                    });
                let is_comparison = matches!(
                    operator,
                    BinaryOp::Equal
                        | BinaryOp::NotEqual
                        | BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                );
                let borrowed = numeric.is_none() && is_comparison;
                let result_type = if is_comparison {
                    Type::Bool
                } else if let Some(kind) = numeric {
                    match kind {
                        NumericBinaryKind::Integer(integer) => Type::Integer(integer),
                        NumericBinaryKind::Float(float) => Type::Float(float),
                    }
                } else {
                    self.expression_type(expression)
                        .filter(Type::is_concrete_type)
                        .unwrap_or(Type::Unit)
                };
                Ok(HirExpression::Binary {
                    left: Box::new(if borrowed {
                        self.borrowed_operand(left)?
                    } else {
                        self.expression(left)?
                    }),
                    operator: *operator,
                    right: Box::new(if borrowed {
                        self.borrowed_operand(right)?
                    } else {
                        self.expression(right)?
                    }),
                    numeric,
                    result_type,
                    span: *span,
                })
            }
            Expr::Logical {
                left,
                operator,
                right,
                span,
            } => Ok(HirExpression::Logical {
                left: Box::new(self.expression(left)?),
                operator: *operator,
                right: Box::new(self.expression(right)?),
                span: *span,
            }),
            Expr::Call { .. } => self.call_expression(expression),
            Expr::RecordLiteral { path, fields, span } => {
                let path = self.resolve_self_path(path);
                let path = self.imported_variant_path(&path).unwrap_or(path);
                let (type_id, variant) = if path.len() >= 2 {
                    let enum_name = path[..path.len() - 1].join("::");
                    if let Some(type_id) = self.types.names.get(&enum_name) {
                        (*type_id, Some(path.last().unwrap().clone()))
                    } else {
                        (self.type_id(&path.join("::"), *span)?, None)
                    }
                } else {
                    (self.type_id(path.last().unwrap(), *span)?, None)
                };
                if matches!(
                    self.type_definitions.get(type_id),
                    Some(HirTypeDefinition::Struct {
                        opaque_native: true,
                        ..
                    })
                ) {
                    return Err(CompileError::unsupported(
                        format!(
                            "cannot construct opaque type `{}` from fields",
                            path.join("::")
                        ),
                        *span,
                    ));
                }
                Ok(HirExpression::ConstructRecord {
                    type_id,
                    expected: self.constructor_type(expression, type_id)?,
                    variant,
                    fields: fields
                        .iter()
                        .map(|field| Ok((field.name.clone(), self.expression(&field.value)?)))
                        .collect::<Result<_, CompileError>>()?,
                    span: *span,
                })
            }
            Expr::Try { operand, span } if self.in_function => {
                self.lower_try_expression(operand, *span)
            }
            Expr::Closure {
                is_move,
                parameters,
                return_type,
                body,
                span,
            } => self.lower_closure(
                expression,
                *is_move,
                parameters,
                return_type.as_ref(),
                body,
                *span,
            ),
            Expr::Match { value, arms, span } => {
                let scrutinee_type = self
                    .expression_type(value)
                    .filter(Type::is_concrete_type)
                    .unwrap_or(Type::Unit);
                let result_type = self
                    .expression_type(expression)
                    .filter(Type::is_concrete_type)
                    .unwrap_or(Type::Unit);
                let value = Box::new(self.expression(value)?);
                let mut lowered_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let plan = self
                        .typeck_results
                        .executable_pattern(self.pattern_id(&arm.pattern)?)
                        .ok_or_else(|| {
                            CompileError::new(
                                "match arm has no resolved pattern",
                                arm.pattern.span(),
                            )
                        })?;
                    let guard = if let Some(guard_expr) = &arm.guard {
                        let guard_first_local = self.mutable.len();
                        self.scopes.push(HashMap::new());
                        let guard_refs = !matches!(scrutinee_type, Type::Reference { .. });
                        let mut guard_arm_locals = HashMap::new();
                        let guard_pattern = self.pattern(
                            plan,
                            &scrutinee_type,
                            guard_refs.then_some(false),
                            guard_refs,
                            &mut guard_arm_locals,
                            arm.pattern.span(),
                        )?;
                        let condition = self.expression(guard_expr)?;
                        self.scopes.pop();
                        let guard_locals = (guard_first_local..self.mutable.len()).collect();
                        Some(HirMatchGuard {
                            pattern: guard_pattern,
                            guard_refs,
                            condition,
                            guard_locals,
                            span: guard_expr.span(),
                        })
                    } else {
                        None
                    };
                    let first_local = self.mutable.len();
                    self.scopes.push(HashMap::new());
                    let mut arm_locals = HashMap::new();
                    let pattern = self.pattern(
                        plan,
                        &scrutinee_type,
                        None,
                        false,
                        &mut arm_locals,
                        arm.pattern.span(),
                    )?;
                    self.record_pattern_def_spans(&arm.pattern);
                    let arm_type = self
                        .expression_type(&arm.expression)
                        .filter(Type::is_concrete_type)
                        .unwrap_or_else(|| result_type.clone());
                    let expression = self.expression(&arm.expression)?;
                    self.scopes.pop();
                    let mut statements = vec![HirStatement::Expression {
                        expression,
                        terminated: false,
                        span: arm.pattern.span(),
                    }];
                    for local in (first_local..self.mutable.len()).rev() {
                        if self.should_drop_local_on_scope_exit(local) {
                            statements.push(HirStatement::DropLocal {
                                local,
                                scope_exit: true,
                                span: arm.pattern.span(),
                            });
                        }
                    }
                    lowered_arms.push(HirMatchArm {
                        pattern,
                        guard,
                        expression: HirExpression::Block {
                            statements,
                            result_type: arm_type,
                            span: arm.pattern.span(),
                        },
                        span: arm.pattern.span(),
                    });
                }
                Ok(HirExpression::Match {
                    value,
                    scrutinee_type,
                    arms: lowered_arms,
                    result_type,
                    span: *span,
                })
            }
            Expr::Tuple { elements, span } => Ok(HirExpression::Tuple {
                expected: self.aggregate_type(expression)?,
                elements: elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<_, _>>()?,
                span: *span,
            }),
            Expr::Array {
                elements,
                repeat,
                span,
            } => Ok(HirExpression::Array {
                expected: self.aggregate_type(expression)?,
                elements: elements
                    .iter()
                    .map(|element| self.expression(element))
                    .collect::<Result<_, _>>()?,
                repeat: repeat
                    .as_ref()
                    .map(|value| self.expression(value).map(Box::new))
                    .transpose()?,
                span: *span,
            }),
            Expr::Range { start, end, span } => Ok(HirExpression::Range {
                start: Box::new(self.expression(start)?),
                end: Box::new(self.expression(end)?),
                span: *span,
            }),
            Expr::If {
                condition,
                then_branch,
                else_branch,
                span,
            } => {
                let result_type = self
                    .expression_type(expression)
                    .filter(Type::is_concrete_type)
                    .unwrap_or(Type::Unit);
                Ok(HirExpression::If {
                    condition: Box::new(self.expression(condition)?),
                    then_branch: self.block_statements(then_branch)?,
                    else_branch: else_branch
                        .as_ref()
                        .map(|branch| self.expression(branch).map(Box::new))
                        .transpose()?,
                    result_type,
                    span: *span,
                })
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                span,
            } => self.lower_if_let_expression(
                expression,
                pattern,
                value,
                then_branch,
                else_branch.as_deref(),
                *span,
            ),
            Expr::Block(block) => {
                let result_type = self
                    .expression_type(expression)
                    .filter(Type::is_concrete_type)
                    .unwrap_or_else(|| self.statements_result_type(&block.statements));
                Ok(HirExpression::Block {
                    statements: self.block_statements(block)?,
                    result_type,
                    span: block.span,
                })
            }
            _ => Err(CompileError::unsupported(
                "expression is not supported by the bytecode backend yet",
                expression.span(),
            )),
        }
    }

    #[inline(never)]
    fn lower_if_let_expression(
        &mut self,
        expression: &'a Expr,
        pattern: &'a crate::ast::Pattern,
        value: &'a Expr,
        then_branch: &'a Block,
        else_branch: Option<&'a Expr>,
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        let scrutinee_type = self
            .expression_type(value)
            .filter(Type::is_concrete_type)
            .unwrap_or(Type::Unit);
        let result_type = self
            .expression_type(expression)
            .filter(Type::is_concrete_type)
            .unwrap_or(Type::Unit);
        let value = Box::new(self.expression(value)?);
        let plan = self
            .typeck_results
            .executable_pattern(self.pattern_id(pattern)?)
            .ok_or_else(|| CompileError::new("`if let` has no resolved pattern", pattern.span()))?;
        let first_local = self.mutable.len();
        self.scopes.push(HashMap::new());
        let mut arm_locals = HashMap::new();
        let lowered_pattern = self.pattern(
            plan,
            &scrutinee_type,
            None,
            false,
            &mut arm_locals,
            pattern.span(),
        )?;
        self.record_pattern_def_spans(pattern);
        let after_pattern_local = self.mutable.len();
        let mut then_statements = self.block_statements(then_branch)?;
        self.scopes.pop();
        if else_branch.is_none()
            && let Some(HirStatement::Expression { terminated, .. }) = then_statements
                .iter_mut()
                .rev()
                .find(|stmt| !matches!(stmt, HirStatement::DropLocal { .. }))
        {
            *terminated = true;
        }
        for local in (first_local..after_pattern_local).rev() {
            if self.should_drop_local_on_scope_exit(local) {
                then_statements.push(HirStatement::DropLocal {
                    local,
                    scope_exit: true,
                    span: then_branch.span,
                });
            }
        }
        let then_arm = HirMatchArm {
            pattern: lowered_pattern,
            guard: None,
            expression: HirExpression::Block {
                statements: then_statements,
                result_type: result_type.clone(),
                span: then_branch.span,
            },
            span: pattern.span(),
        };
        let else_expr = match else_branch {
            Some(branch) => self.expression(branch)?,
            None => HirExpression::Literal {
                value: HirLiteral::Unit,
                span,
            },
        };
        let else_arm = HirMatchArm {
            pattern: HirPattern::Wildcard,
            guard: None,
            expression: else_expr,
            span,
        };
        Ok(HirExpression::Match {
            value,
            scrutinee_type,
            arms: vec![then_arm, else_arm],
            result_type,
            span,
        })
    }
}
