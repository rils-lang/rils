use super::*;
use crate::ast::BinaryOp;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn expression(&mut self, expression: &Expr) -> Result<HirExpression, CompileError> {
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
            && let Some(expected) = self
                .expression_type(expression)
                .map(|ty| self.resolved_signature_type(&ty))
            && rils_frontend::standard_library::empty_native_self_factory_result_matches(
                symbol, &expected,
            )
        {
            *return_type = Some(expected);
        }
        if let HirExpression::CallNative {
            symbol,
            return_type,
            ..
        } = &mut value
            && rils_builtins::requires_native_callback(symbol)
        {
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
            *return_type = Some(expected);
        }
        let constructs_storage = matches!(
            expression,
            Expr::Call { .. }
                | Expr::Path { .. }
                | Expr::GenericPath { .. }
                | Expr::RecordLiteral { .. }
                | Expr::Tuple { .. }
                | Expr::Array { .. }
                | Expr::If { .. }
                | Expr::Match { .. }
                | Expr::Block(_)
        );
        if constructs_storage
            && let Some(expected) = self
                .expression_type(expression)
                .map(|ty| self.resolved_signature_type(&ty))
            && rils_frontend::semantic::requires_storage_declaration(&expected)
        {
            return Ok(HirExpression::ApplyStorage {
                value: Box::new(value),
                expected,
                span: expression.span(),
            });
        }
        Ok(value)
    }

    fn expression_value(&mut self, expression: &Expr) -> Result<HirExpression, CompileError> {
        let expression_id = self.expression_id(expression)?;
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
                if let Some(local) = self.lookup(name) {
                    Ok(HirExpression::Local { local, span: *span })
                } else if let Some(callable) = self.resolved_value(expression_id) {
                    self.function_value(callable.function, expression)
                } else {
                    Err(CompileError::unsupported(
                        format!("bytecode backend cannot resolve non-local value `{name}`"),
                        *span,
                    ))
                }
            }
            Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. } => {
                let segments = self.resolve_self_path(segments);
                if let Some(member) = self.native_associated_member(&segments, expression)
                    && member.kind == rils_builtins::BuiltinMemberKind::Constant
                    && let Some(symbol) = member.native_symbol
                {
                    return Ok(HirExpression::CallNative {
                        symbol: symbol.into(),
                        return_type: None,
                        arguments: Vec::new(),
                        span: *span,
                    });
                }
                if let Some(callable) = self.resolved_value(expression_id) {
                    return self.function_value(callable.function, expression);
                }
                if let Some(symbol) = self.native_associated_symbol(&segments, expression) {
                    return self.native_function_value(symbol, expression);
                }
                let (type_id, variant) = self.enum_variant_path(&segments, *span)?;
                if matches!(&self.type_definitions[type_id], HirTypeDefinition::Enum { variants, .. }
                    if variants.iter().any(|entry| matches!(entry, EnumVariant::Tuple { name, .. } if name == &variant)))
                {
                    return self.variant_constructor_value(expression, type_id, variant, *span);
                }
                Ok(HirExpression::ConstructUnitVariant {
                    type_id,
                    expected: self.constructor_type(expression, type_id)?,
                    variant,
                    span: *span,
                })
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
            Expr::Member { object, name, span } if self.resolved_value(expression_id).is_some() => {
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
                    receiver: Box::new(self.method_receiver(object, receiver)?),
                    span: *span,
                })
            }
            Expr::Index { span, .. } | Expr::Member { span, .. } => Ok(HirExpression::Place {
                place: self.place(expression)?,
                span: *span,
            }),
            Expr::Assign {
                target,
                value,
                span,
            } => match target.as_ref() {
                Expr::Variable { name, .. } => {
                    let local = self.lookup(name).ok_or_else(|| {
                        CompileError::unsupported(format!("unknown local `{name}`"), target.span())
                    })?;
                    if !self.mutable[local] {
                        return Err(CompileError::unsupported(
                            format!("cannot assign to immutable local `{name}`"),
                            *span,
                        ));
                    }
                    Ok(HirExpression::Assign {
                        local,
                        value: Box::new(self.expression(value)?),
                        span: *span,
                    })
                }
                Expr::Index { .. } | Expr::Member { .. } => Ok(HirExpression::AssignPlace {
                    place: self.place(target)?,
                    value: Box::new(self.expression(value)?),
                    span: *span,
                }),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => Ok(HirExpression::AssignDereference {
                    reference: Box::new(self.expression(operand)?),
                    value: Box::new(self.expression(value)?),
                    span: *span,
                }),
                _ => Err(CompileError::unsupported(
                    "assignment place is not supported by the bytecode backend yet",
                    *span,
                )),
            },
            Expr::Unary {
                operator,
                operand,
                span,
            } => Ok(HirExpression::Unary {
                operator: *operator,
                operand: Box::new(self.expression(operand)?),
                span: *span,
            }),
            Expr::Cast {
                operand,
                target,
                span,
            } => {
                let crate::types::Type::Integer(target) = target else {
                    return Err(CompileError::unsupported(
                        "`as` currently supports concrete integer target types only",
                        *span,
                    ));
                };
                Ok(HirExpression::Cast {
                    operand: Box::new(self.expression(operand)?),
                    target: *target,
                    span: *span,
                })
            }
            Expr::Borrow {
                mutable,
                target,
                span,
            } => match target.as_ref() {
                Expr::Variable { name, .. } => {
                    let local = self.lookup(name).ok_or_else(|| {
                        CompileError::unsupported(format!("unknown local `{name}`"), target.span())
                    })?;
                    Ok(HirExpression::BorrowLocal {
                        local,
                        mutable: *mutable,
                        span: *span,
                    })
                }
                Expr::Index { .. } | Expr::Member { .. } => Ok(HirExpression::BorrowPlace {
                    place: self.place(target)?,
                    mutable: *mutable,
                    span: *span,
                }),
                Expr::Unary {
                    operator: UnaryOp::Dereference,
                    operand,
                    ..
                } => Ok(HirExpression::Reborrow {
                    reference: Box::new(self.expression(operand)?),
                    mutable: *mutable,
                    span: *span,
                }),
                _ => Err(CompileError::unsupported(
                    "borrow place is not supported by the bytecode backend yet",
                    *span,
                )),
            },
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
                let integer = self.expression_type(left).and_then(|value| match value {
                    Type::Integer(integer) => Some(integer),
                    _ => None,
                });
                let numeric = self.expression_type(left).is_some_and(|ty| ty.is_numeric());
                let borrowed = !numeric
                    && matches!(
                        operator,
                        BinaryOp::Equal
                            | BinaryOp::NotEqual
                            | BinaryOp::Less
                            | BinaryOp::LessEqual
                            | BinaryOp::Greater
                            | BinaryOp::GreaterEqual
                    );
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
                    integer,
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
            Expr::Call {
                callee,
                arguments,
                span,
            } => {
                if let Some(rils_frontend::semantic::ResolvedCall::SumConstructor { name }) =
                    self.typeck_results.resolved_call(expression_id)
                {
                    return self.sum_constructor(expression, name, arguments, *span);
                }
                if matches!(
                    self.typeck_results.resolved_call(expression_id),
                    Some(rils_frontend::semantic::ResolvedCall::IteratorIdentity)
                ) {
                    let receiver = match callee.as_ref() {
                        Expr::Member { object, .. } if arguments.is_empty() => object.as_ref(),
                        Expr::Path { .. } | Expr::QualifiedPath { .. } if arguments.len() == 1 => {
                            &arguments[0]
                        }
                        _ => {
                            return Err(CompileError::unsupported(
                                "invalid iterator identity call",
                                *span,
                            ));
                        }
                    };
                    return self.expression(receiver);
                }
                if let Some((name, signature, capability)) = self
                    .resolved_import(expression_id)
                    .map(|(name, signature, capability)| {
                        (name.to_owned(), signature.clone(), capability.to_owned())
                    })
                {
                    let borrowed_format = match callee.as_ref() {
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
                                self.borrowed_operand(argument)
                            } else {
                                self.expression(argument)
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if let Some(symbol) = rils_builtins::builtin_function(&name)
                        .and_then(|declaration| declaration.native_symbol)
                        .or_else(|| rils_builtins::native_member(&name).map(|_| name.as_str()))
                    {
                        return Ok(HirExpression::CallNative {
                            symbol: symbol.to_owned(),
                            return_type: None,
                            arguments,
                            span: *span,
                        });
                    }
                    return Ok(HirExpression::CallImport {
                        name: name.to_owned(),
                        signature: signature.clone(),
                        capability: capability.to_owned(),
                        arguments,
                        span: *span,
                    });
                }
                if let Expr::QualifiedPath {
                    target,
                    trait_name,
                    trait_arguments,
                    member,
                    ..
                } = callee.as_ref()
                {
                    let resolved_trait = self.signature_type(&Type::Named {
                        name: trait_name.clone(),
                        arguments: trait_arguments.clone(),
                    });
                    if matches!(&resolved_trait, Type::Named { name, .. }
                        if rils_frontend::standard_library::builtin_trait_name(name) == Some("Default"))
                        && member == "default"
                    {
                        if !arguments.is_empty() {
                            return Err(CompileError::unsupported(
                                "Default::default takes no arguments",
                                *span,
                            ));
                        }
                        return self.default_expression(&self.signature_type(target), *span);
                    }
                    let target = self.signature_type(target);
                    let qualified_trait = self
                        .declaration_types
                        .trait_instance(&target, &resolved_trait)
                        .unwrap_or_else(|| resolved_trait.clone());
                    let implementation_trait = self
                        .declaration_types
                        .trait_implementation_template(&target, &qualified_trait)
                        .unwrap_or_else(|| qualified_trait.clone());
                    if let Type::Named { name: owner, .. } = &target
                        && let Some(callable) = self.trait_callables.get(&(
                            owner.clone(),
                            implementation_trait.to_string(),
                            member.clone(),
                        ))
                    {
                        return self.direct_function_call(
                            callable.function,
                            expression,
                            callee,
                            arguments,
                        );
                    }
                    if let Type::Named { name, .. } = &resolved_trait
                        && let Some(trait_name) =
                            rils_frontend::standard_library::builtin_trait_name(name)
                        && let Some(declaration) =
                            rils_frontend::standard_library::builtin_trait_member_for_type(
                                &target, trait_name, member,
                            )
                            .or_else(|| {
                                rils_builtins::builtin_member(trait_name, member)
                                    .filter(|member| member.native_bridge)
                            })
                        && (rils_frontend::standard_library::builtin_owner_name(&target).is_some()
                            || !matches!(&target, Type::Named { .. }))
                        && !matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
                        && self
                            .declaration_types
                            .trait_obligation(&target, &resolved_trait)
                            == rils_frontend::semantic::TraitObligation::Satisfied
                        && let Some(symbol) = declaration.native_symbol
                    {
                        return Ok(HirExpression::CallNative {
                            symbol: symbol.into(),
                            return_type: None,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    if let (
                        Type::Named { name: owner, .. },
                        Type::Named {
                            name: trait_name, ..
                        },
                    ) = (&target, &resolved_trait)
                        && let Some(callable) = self.trait_callables.get(&(
                            owner.clone(),
                            trait_name.clone(),
                            member.clone(),
                        ))
                    {
                        return self.direct_function_call(
                            callable.function,
                            expression,
                            callee,
                            arguments,
                        );
                    }
                    if let Some(callable) = self.resolved_definition(expression_id)
                        && self
                            .generated
                            .templates
                            .get(&callable.function)
                            .is_none_or(|declaration| declaration.name == member)
                    {
                        return self.direct_function_call(
                            callable.function,
                            expression,
                            callee,
                            arguments,
                        );
                    }
                    if let Type::Named { name, .. } = &resolved_trait
                        && rils_frontend::standard_library::builtin_trait_name(name)
                            == Some("Clone")
                        && !self.declaration_types.is_declared_type(name)
                        && member == "clone"
                        && arguments.len() == 1
                    {
                        let symbol = rils_builtins::builtin_member("Clone", "clone")
                            .and_then(|member| member.native_symbol)
                            .ok_or_else(|| {
                                CompileError::unsupported("Clone has no native symbol", *span)
                            })?;
                        return Ok(HirExpression::CallNative {
                            symbol: symbol.to_owned(),
                            return_type: None,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    return Err(CompileError::unsupported(
                        format!(
                            "semantic analysis did not resolve UFCS call `<{target} as {trait_name}>::{member}`"
                        ),
                        *span,
                    ));
                }
                if let Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } =
                    callee.as_ref()
                {
                    let segments = self.resolve_self_path(segments);
                    if let Some(callable) = self.resolved_definition(expression_id) {
                        return self.direct_function_call(
                            callable.function,
                            expression,
                            callee,
                            arguments,
                        );
                    }
                    if matches!(callee.as_ref(), Expr::Path { .. })
                        && let Some(call) =
                            self.concrete_trait_associated_call(expression, &segments, arguments)?
                    {
                        return Ok(call);
                    }
                    if let [type_name, _] = segments.as_slice()
                        && let Some(target) = crate::types::IntegerType::from_name(type_name)
                        && let Some(rils_frontend::semantic::ResolvedCall::NumericIntrinsic {
                            symbol,
                            receiver: None,
                        }) = self.typeck_results.resolved_call(expression_id)
                    {
                        let method = symbol
                            .rsplit("::")
                            .next()
                            .expect("intrinsic path has a member");
                        return Ok(HirExpression::CallNative {
                            symbol: format!("core::integer::{}::{method}", target.name()),
                            return_type: None,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    if let Some(host_name) = self.resolved_host(expression_id)
                        && let Some(function) = self.host_function(host_name, arguments, *span)?
                    {
                        return Ok(HirExpression::CallImport {
                            name: function.name,
                            signature: function.signature,
                            capability: function.capability,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    if let Some(call) =
                        self.bound_associated_call(expression, callee, &segments, arguments)?
                    {
                        return Ok(call);
                    }
                    if let Some(symbol) = self.native_associated_symbol(&segments, callee) {
                        return Ok(HirExpression::CallNative {
                            symbol: symbol.to_owned(),
                            return_type: None,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    if let [.., _, member_name] = segments.as_slice()
                        && let Type::Named {
                            name: resolved_name,
                            ..
                        } = self
                            .signature_type(&Type::named(segments[..segments.len() - 1].join("::")))
                        && !self.declaration_types.is_declared_type(&resolved_name)
                        && let Some(trait_name) =
                            rils_frontend::standard_library::builtin_trait_name(&resolved_name)
                        && rils_builtins::builtin(trait_name).is_some_and(|declaration| {
                            declaration.kind == rils_builtins::BuiltinKind::Trait
                        })
                        && let Some(trait_member) =
                            rils_builtins::builtin_member(trait_name, member_name)
                        && trait_member.receiver.is_some()
                        && let Some(symbol) = arguments
                            .first()
                            .and_then(|receiver| self.expression_type(receiver))
                            .and_then(|receiver| {
                                let receiver = match receiver {
                                    Type::Reference { inner, .. } => *inner,
                                    receiver => receiver,
                                };
                                rils_frontend::standard_library::builtin_trait_member_for_type(
                                    &receiver,
                                    trait_name,
                                    member_name,
                                )
                                .and_then(|member| member.native_symbol)
                            })
                            .or(trait_member.native_symbol)
                    {
                        return Ok(HirExpression::CallNative {
                            symbol: symbol.to_owned(),
                            return_type: None,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    let (type_id, variant) = self.enum_variant_path(&segments, *span)?;
                    return Ok(HirExpression::ConstructTupleVariant {
                        type_id,
                        expected: self.constructor_type(expression, type_id)?,
                        variant,
                        fields: arguments
                            .iter()
                            .map(|argument| self.expression(argument))
                            .collect::<Result<_, _>>()?,
                        span: *span,
                    });
                }
                if let Expr::Member { object, name, .. } = callee.as_ref() {
                    let concrete_call = self.concrete_builtin_call(object, name);
                    let resolved_call = self
                        .typeck_results
                        .resolved_call(expression_id)
                        .or(concrete_call.as_ref());
                    if let Some(method) = self
                        .bound_receiver_method(object, name)?
                        .or(self.resolved_definition(expression_id))
                    {
                        let mut lowered = Vec::with_capacity(
                            arguments.len() + usize::from(method.receiver.is_some()),
                        );
                        if let Some(receiver) = method.receiver {
                            lowered.push(self.method_receiver(object, receiver)?);
                        }
                        lowered.extend(
                            arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<Vec<_>, _>>()?,
                        );
                        return Ok(HirExpression::Call {
                            function: self
                                .instantiate_bound_method(method, object, expression, arguments)?,
                            arguments: lowered,
                            span: *span,
                        });
                    }
                    if let Some(rils_frontend::semantic::ResolvedCall::Native {
                        symbol,
                        receiver,
                    }) = resolved_call
                    {
                        let receiver = receiver.ok_or_else(|| {
                            CompileError::unsupported("native method requires a receiver", *span)
                        })?;
                        let receiver = self.method_receiver(
                            object,
                            match receiver {
                                rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
                                rils_builtins::ReceiverMode::Shared => {
                                    ReceiverMode::Reference { mutable: false }
                                }
                                rils_builtins::ReceiverMode::Mutable => {
                                    ReceiverMode::Reference { mutable: true }
                                }
                            },
                        )?;
                        let mut lowered = Vec::with_capacity(arguments.len() + 1);
                        lowered.push(receiver);
                        lowered.extend(
                            arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<Vec<_>, _>>()?,
                        );
                        return Ok(HirExpression::CallNative {
                            symbol: (*symbol).to_owned(),
                            return_type: None,
                            arguments: lowered,
                            span: *span,
                        });
                    }
                    if let Some(rils_frontend::semantic::ResolvedCall::TraitDefault {
                        trait_name,
                        method,
                        receiver,
                    }) = resolved_call
                    {
                        let name = format!("@{}_{}", trait_name.to_ascii_lowercase(), method);
                        let symbol = if self.namespace.is_empty() {
                            name
                        } else {
                            format!("{}::{name}", self.namespace)
                        };
                        let function = *self.functions.get(&symbol).ok_or_else(|| {
                            CompileError::unsupported(
                                format!(
                                    "exported {trait_name} default `{method}` has no compiled body"
                                ),
                                *span,
                            )
                        })?;
                        let mut actual =
                            vec![self.expression_type(object).unwrap_or(Type::Unknown)];
                        if *receiver != rils_builtins::ReceiverMode::Owned {
                            actual[0] = Type::Reference {
                                mutable: *receiver == rils_builtins::ReceiverMode::Mutable,
                                inner: Box::new(actual[0].clone()),
                            };
                        }
                        actual.extend(arguments.iter().map(|argument| {
                            self.expression_type(argument).unwrap_or(Type::Unknown)
                        }));
                        let function = self.instantiate_function(
                            function,
                            &actual,
                            self.expression_type(expression).as_ref(),
                            &[],
                            *span,
                        )?;
                        let receiver = self.method_receiver(
                            object,
                            match receiver {
                                rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
                                rils_builtins::ReceiverMode::Shared => {
                                    ReceiverMode::Reference { mutable: false }
                                }
                                rils_builtins::ReceiverMode::Mutable => {
                                    ReceiverMode::Reference { mutable: true }
                                }
                            },
                        )?;
                        let mut lowered = Vec::with_capacity(arguments.len() + 1);
                        lowered.push(receiver);
                        lowered.extend(
                            arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<Vec<_>, _>>()?,
                        );
                        return Ok(HirExpression::Call {
                            function,
                            arguments: lowered,
                            span: *span,
                        });
                    }
                    if let Some(rils_frontend::semantic::ResolvedCall::NumericIntrinsic {
                        symbol,
                        receiver: Some(_),
                    }) = resolved_call
                    {
                        let mut lowered = Vec::with_capacity(arguments.len() + 1);
                        lowered.push(self.expression(object)?);
                        lowered.extend(
                            arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<Vec<_>, _>>()?,
                        );
                        return Ok(HirExpression::CallNative {
                            symbol: (*symbol).to_owned(),
                            return_type: None,
                            arguments: lowered,
                            span: *span,
                        });
                    }
                    if self.resolved_host(expression_id).is_some()
                        && let Some(host) = self.host_method(object, name, arguments, *span)?
                    {
                        let receiver = match host.receiver {
                            Some(HostReceiver::Value) => ReceiverMode::Owned,
                            Some(HostReceiver::Ref) => ReceiverMode::Reference { mutable: false },
                            Some(HostReceiver::RefMut) => ReceiverMode::Reference { mutable: true },
                            None => unreachable!("host_method only returns receiver methods"),
                        };
                        let mut lowered = Vec::with_capacity(arguments.len() + 1);
                        // Host ABI methods always receive the opaque handle by value.  The
                        // receiver mode still controls borrowing/ownership at the source
                        // level, but a `&self`/`&mut self` receiver must be dereferenced
                        // before crossing the import boundary (otherwise the VM passes a
                        // reference value and the host reports `expected HostHandle`).
                        let receiver_value = self.method_receiver(object, receiver)?;
                        lowered.push(match receiver {
                            ReceiverMode::Owned => receiver_value,
                            ReceiverMode::Reference { .. } => HirExpression::Unary {
                                operator: UnaryOp::Dereference,
                                operand: Box::new(receiver_value),
                                span: *span,
                            },
                        });
                        lowered.extend(
                            arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<Vec<_>, _>>()?,
                        );
                        return Ok(HirExpression::CallImport {
                            name: host.name.clone(),
                            signature: host.signature.clone(),
                            capability: host.capability.clone(),
                            arguments: lowered,
                            span: *span,
                        });
                    }
                    return Err(CompileError::unsupported(
                        format!(
                            "semantic analysis did not resolve method call `{name}` on `{}`",
                            self.expression_type(object).unwrap_or(Type::Unknown)
                        ),
                        *span,
                    ));
                }
                if let Expr::Variable { name, .. } = callee.as_ref()
                    && self.lookup(name).is_none()
                    && let Some(callable) = self.resolved_definition(expression_id)
                {
                    return self.direct_function_call(
                        callable.function,
                        expression,
                        callee,
                        arguments,
                    );
                }
                if let Expr::Variable { name, .. } = callee.as_ref()
                    && self.lookup(name).is_none()
                    && let Some(host_name) = self.resolved_host(expression_id)
                    && let Some(function) = self.host_function(host_name, arguments, *span)?
                {
                    return Ok(HirExpression::CallImport {
                        name: function.name,
                        signature: function.signature,
                        capability: function.capability,
                        arguments: arguments
                            .iter()
                            .map(|argument| self.expression(argument))
                            .collect::<Result<_, _>>()?,
                        span: *span,
                    });
                }
                Ok(HirExpression::CallValue {
                    callee: Box::new(self.expression(callee)?),
                    arguments: arguments
                        .iter()
                        .map(|argument| self.expression(argument))
                        .collect::<Result<_, _>>()?,
                    span: *span,
                })
            }
            Expr::RecordLiteral { path, fields, span } => {
                let path = self.resolve_self_path(path);
                let (type_id, variant) = if path.len() >= 2 {
                    let enum_name = path[..path.len() - 1].join("::");
                    if let Some(type_id) = self.types.get(&enum_name) {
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
            Expr::Try { operand, span } if self.in_function => Ok(HirExpression::Try {
                operand: Box::new(self.expression(operand)?),
                span: *span,
            }),
            Expr::Match { value, arms, span } => {
                let value = Box::new(self.expression(value)?);
                let mut lowered_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let first_local = self.mutable.len();
                    self.scopes.push(HashMap::new());
                    let pattern = self.pattern(&arm.pattern)?;
                    let expression = self.expression(&arm.expression)?;
                    self.scopes.pop();
                    let mut statements = vec![HirStatement::Expression {
                        expression,
                        terminated: false,
                        span: arm.pattern.span(),
                    }];
                    for local in (first_local..self.mutable.len()).rev() {
                        if !self.captured.contains(&local) {
                            statements.push(HirStatement::DropLocal {
                                local,
                                span: arm.pattern.span(),
                            });
                        }
                    }
                    lowered_arms.push(HirMatchArm {
                        pattern,
                        expression: HirExpression::Block {
                            statements,
                            span: arm.pattern.span(),
                        },
                        span: arm.pattern.span(),
                    });
                }
                Ok(HirExpression::Match {
                    value,
                    arms: lowered_arms,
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
            } => Ok(HirExpression::If {
                condition: Box::new(self.expression(condition)?),
                then_branch: self.block_statements(then_branch)?,
                else_branch: else_branch
                    .as_ref()
                    .map(|branch| self.expression(branch).map(Box::new))
                    .transpose()?,
                span: *span,
            }),
            Expr::Block(block) => Ok(HirExpression::Block {
                statements: self.block_statements(block)?,
                span: block.span,
            }),
            _ => Err(CompileError::unsupported(
                "expression is not supported by the bytecode backend yet",
                expression.span(),
            )),
        }
    }
}
