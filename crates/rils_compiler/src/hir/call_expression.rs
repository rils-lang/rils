//! Lower direct, trait, native, and indirect calls through their resolved identity.
use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn call_expression(
        &mut self,
        expression: &'a Expr,
    ) -> Result<HirExpression, CompileError> {
        let Expr::Call {
            callee,
            arguments,
            span,
        } = expression
        else {
            unreachable!("call expression")
        };
        let expression_id = self.expression_id(expression)?;
        if let Some(rils_frontend::semantic::ResolvedCall::SumConstructor { name }) =
            self.typeck_results.resolved_call(expression_id)
        {
            return self.sum_constructor(expression, name, arguments, *span);
        }
        if matches!(
            self.typeck_results.resolved_call(expression_id),
            Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl { .. })
        ) && let Some(call) = self.resolved_trait_default_call(expression)?
        {
            return Ok(call);
        }
        if let Some((name, signature, capability)) =
            self.resolved_import(expression_id)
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
                    return_type: Type::Unknown,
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
            if let Some((implementation, receiver)) =
                self.declaration_types
                    .builtin_impl_method(&target, Some(&qualified_trait), member)
            {
                let name = rils_frontend::builtin_impl_function_name(implementation, member);
                return self.declared_body_call(expression, &name, receiver);
            }
            if let Some(callable) = self.source_trait_callable(&target, &qualified_trait, member) {
                return self.direct_function_call(callable.function, expression, callee, arguments);
            }
            if let Some(expr) =
                self.lower_numeric_conversion(&target, &qualified_trait, member, arguments, *span)?
            {
                return Ok(expr);
            }
            if let Type::Named { name, .. } = &resolved_trait
                && let Some(trait_name) = rils_frontend::standard_library::builtin_trait_name(name)
                && let Some(declaration) =
                    rils_frontend::standard_library::builtin_trait_member_for_type(
                        &target, trait_name, member,
                    )
                    .or_else(|| {
                        rils_builtins::builtin_member(trait_name, member)
                            .filter(|member| member.native_bridge)
                    })
                && ((!declaration.required && declaration.native_bridge)
                    || ((rils_frontend::standard_library::builtin_owner_name(&target).is_some()
                        || !matches!(&target, Type::Named { .. }))
                        && !matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))))
                && self
                    .declaration_types
                    .trait_obligation(&target, &resolved_trait)
                    == rils_frontend::semantic::TraitObligation::Satisfied
                && let Some(symbol) = declaration.native_symbol
            {
                return Ok(HirExpression::CallNative {
                    symbol: symbol.into(),
                    return_type: Type::Unknown,
                    arguments: arguments
                        .iter()
                        .map(|argument| self.expression(argument))
                        .collect::<Result<_, _>>()?,
                    span: *span,
                });
            }
            if let Some(callable) = self.resolved_definition(expression_id)
                && self
                    .generated
                    .templates
                    .get(&callable.function)
                    .is_none_or(|declaration| declaration.name == member)
            {
                return self.direct_function_call(callable.function, expression, callee, arguments);
            }
            if let Type::Named { name, .. } = &resolved_trait
                && rils_frontend::standard_library::builtin_trait_name(name) == Some("Clone")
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
                    return_type: Type::Unknown,
                    arguments: arguments
                        .iter()
                        .map(|argument| self.expression(argument))
                        .collect::<Result<_, _>>()?,
                    span: *span,
                });
            }
            if let Some(call) = self.resolved_trait_default_call(expression)? {
                return Ok(call);
            }
            return Err(CompileError::unsupported(
                format!(
                    "semantic analysis did not resolve UFCS call `<{target} as {trait_name}>::{member}`"
                ),
                *span,
            ));
        }
        if let Expr::Path { segments, .. } | Expr::GenericPath { segments, .. } = callee.as_ref() {
            if let [name] = segments.as_slice() {
                match self.lookup_binding(name) {
                    Some(ScopedBinding::Local(_) | ScopedBinding::GuardRef(_)) => {
                        return Ok(HirExpression::CallValue {
                            callee: Box::new(self.expression(callee)?),
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    Some(ScopedBinding::DirectFunction(function)) => {
                        return Ok(HirExpression::Call {
                            function,
                            arguments: arguments
                                .iter()
                                .map(|argument| self.expression(argument))
                                .collect::<Result<_, _>>()?,
                            span: *span,
                        });
                    }
                    Some(ScopedBinding::GenericTemplate(template)) => {
                        return self.call_local_generic(&template, expression, callee, arguments);
                    }
                    None => {
                        if self.module_local(callee.span()).is_some() {
                            return Ok(HirExpression::CallValue {
                                callee: Box::new(self.expression(callee)?),
                                arguments: arguments
                                    .iter()
                                    .map(|argument| self.expression(argument))
                                    .collect::<Result<_, _>>()?,
                                span: *span,
                            });
                        }
                    }
                }
            }
            let segments = self.resolve_self_path(segments);
            if let Some(callable) = self.resolved_definition(expression_id) {
                return self.direct_function_call(callable.function, expression, callee, arguments);
            }
            if matches!(
                callee.as_ref(),
                Expr::Path { .. } | Expr::GenericPath { .. }
            ) && let Some(call) =
                self.concrete_trait_associated_call(expression, callee, &segments, arguments)?
            {
                return Ok(call);
            }
            if let Some(call) = self.resolved_trait_default_call(expression)? {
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
                    return_type: Type::Unknown,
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
            if let Some(call) =
                self.concrete_associated_trait_call(expression, callee, &segments, arguments)?
            {
                return Ok(call);
            }
            if let Some(symbol) = self.native_associated_symbol(&segments, callee) {
                return Ok(HirExpression::CallNative {
                    symbol: symbol.to_owned(),
                    return_type: Type::Unknown,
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
                } = self.signature_type(&Type::named(segments[..segments.len() - 1].join("::")))
                && !self.declaration_types.is_declared_type(&resolved_name)
                && let Some(trait_name) =
                    rils_frontend::standard_library::builtin_trait_name(&resolved_name)
                && rils_builtins::builtin(trait_name).is_some_and(|declaration| {
                    declaration.kind == rils_builtins::BuiltinKind::Trait
                })
                && let Some(trait_member) = rils_builtins::builtin_member(trait_name, member_name)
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
                    return_type: Type::Unknown,
                    arguments: arguments
                        .iter()
                        .map(|argument| self.expression(argument))
                        .collect::<Result<_, _>>()?,
                    span: *span,
                });
            }
            if let Some(rils_frontend::semantic::ResolvedCall::Native {
                symbol,
                receiver: None,
            }) = self.typeck_results.resolved_call(expression_id)
            {
                return Ok(HirExpression::CallNative {
                    symbol: (*symbol).to_owned(),
                    return_type: Type::Unknown,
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
        if let Expr::Member { object, name, .. } = callee.as_ref()
            && name.parse::<usize>().is_err()
            && !self
                .expression_type(object)
                .is_some_and(|ty| self.declaration_types.has_field(&ty, name))
        {
            let concrete_call = self.concrete_builtin_call(object, name, arguments, expression);
            let resolved_call = self
                .typeck_results
                .resolved_call(expression_id)
                .or(concrete_call.as_ref());
            if let Some(method) = self
                .bound_receiver_method(object, name)?
                .or(self.resolved_definition(expression_id))
            {
                let mut lowered =
                    Vec::with_capacity(arguments.len() + usize::from(method.receiver.is_some()));
                if let Some(receiver) = method.receiver {
                    lowered.push(self.source_method_receiver(object, name, receiver)?);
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
            if let Some(rils_frontend::semantic::ResolvedCall::Native { symbol, receiver }) =
                resolved_call
            {
                let receiver = receiver.ok_or_else(|| {
                    CompileError::unsupported("native method requires a receiver", *span)
                })?;
                let receiver = self.method_receiver_for_member(
                    object,
                    name,
                    match receiver {
                        rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
                        rils_builtins::ReceiverMode::Shared => {
                            ReceiverMode::Reference { mutable: false }
                        }
                        rils_builtins::ReceiverMode::Mutable => {
                            ReceiverMode::Reference { mutable: true }
                        }
                    },
                    0,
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
                    return_type: Type::Unknown,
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
                return self.trait_default_call(expression, trait_name, method, *receiver);
            }
            if let Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation,
                method,
                receiver,
                ..
            }) = resolved_call
            {
                let name = rils_frontend::builtin_impl_function_name(implementation, method);
                return self.declared_body_call(expression, &name, *receiver);
            }
            if let Some(rils_frontend::semantic::ResolvedCall::NumericIntrinsic {
                symbol,
                receiver: Some(_),
            }) = resolved_call
            {
                let mut lowered = Vec::with_capacity(arguments.len() + 1);
                lowered.push(self.method_receiver_for_member(
                    object,
                    name,
                    ReceiverMode::Owned,
                    0,
                )?);
                lowered.extend(
                    arguments
                        .iter()
                        .map(|argument| self.expression(argument))
                        .collect::<Result<Vec<_>, _>>()?,
                );
                return Ok(HirExpression::CallNative {
                    symbol: (*symbol).to_owned(),
                    return_type: Type::Unknown,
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
                        numeric: None,
                        result_type: host
                            .signature
                            .parameters
                            .as_ref()
                            .and_then(|params| params.first())
                            .cloned()
                            .unwrap_or(Type::Unit),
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
        if let Expr::Variable { name, .. } = callee.as_ref() {
            match self.lookup_binding(name) {
                Some(ScopedBinding::Local(_) | ScopedBinding::GuardRef(_)) => {
                    return Ok(HirExpression::CallValue {
                        callee: Box::new(self.expression(callee)?),
                        arguments: arguments
                            .iter()
                            .map(|argument| self.expression(argument))
                            .collect::<Result<_, _>>()?,
                        span: *span,
                    });
                }
                Some(ScopedBinding::DirectFunction(function)) => {
                    return Ok(HirExpression::Call {
                        function,
                        arguments: arguments
                            .iter()
                            .map(|argument| self.expression(argument))
                            .collect::<Result<_, _>>()?,
                        span: *span,
                    });
                }
                Some(ScopedBinding::GenericTemplate(template)) => {
                    return self.call_local_generic(&template, expression, callee, arguments);
                }
                None => {}
            }
        }
        if let Expr::Variable { name, .. } = callee.as_ref()
            && self.value_local(name, callee.span()).is_none()
            && let Some(callable) = self.resolved_definition(expression_id)
        {
            return self.direct_function_call(callable.function, expression, callee, arguments);
        }
        if let Expr::Variable { name, .. } = callee.as_ref()
            && self.value_local(name, callee.span()).is_none()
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
        if let Expr::Variable { name, .. } = callee.as_ref()
            && self.value_local(name, callee.span()).is_none()
            && self
                .imported_variant_path(std::slice::from_ref(name))
                .is_some()
        {
            let (type_id, variant) = self.enum_variant_path(std::slice::from_ref(name), *span)?;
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
        Ok(HirExpression::CallValue {
            callee: Box::new(self.expression(callee)?),
            arguments: arguments
                .iter()
                .map(|argument| self.expression(argument))
                .collect::<Result<_, _>>()?,
            span: *span,
        })
    }
}
