//! Resolve associated calls against an instance's declared generic constraints.
use super::*;

fn integer_literal(kind: crate::types::IntegerType, value: bool) -> HirLiteral {
    use crate::types::IntegerType::*;
    match kind {
        I8 => HirLiteral::I8(i8::from(value)),
        I16 => HirLiteral::I16(i16::from(value)),
        I32 => HirLiteral::I32(i32::from(value)),
        I64 => HirLiteral::I64(i64::from(value)),
        I128 => HirLiteral::I128(i128::from(value)),
        Isize => HirLiteral::Isize(isize::from(value)),
        U8 => HirLiteral::U8(u8::from(value)),
        U16 => HirLiteral::U16(u16::from(value)),
        U32 => HirLiteral::U32(u32::from(value)),
        U64 => HirLiteral::U64(u64::from(value)),
        U128 => HirLiteral::U128(u128::from(value)),
        Usize => HirLiteral::Usize(usize::from(value)),
    }
}

impl<'a> FunctionLowerer<'a> {
    pub(super) fn lower_numeric_from_expr(
        &self,
        target: &Type,
        source: &Type,
        lowered: HirExpression,
        span: Span,
    ) -> Option<HirExpression> {
        if !rils_builtins::numeric_from_supported(target, source) {
            return None;
        }
        Some(match (target, source) {
            (Type::Integer(dst), Type::Integer(src)) => HirExpression::Cast {
                operand: Box::new(lowered),
                from: *src,
                target: *dst,
                span,
            },
            (Type::Float(crate::types::FloatType::F32), Type::Integer(_)) => {
                HirExpression::CallNative {
                    symbol: "core::integer::to_f32".into(),
                    return_type: Type::Float(crate::types::FloatType::F32),
                    arguments: vec![lowered],
                    span,
                }
            }
            (Type::Float(crate::types::FloatType::F64), Type::Integer(_)) => {
                HirExpression::CallNative {
                    symbol: "core::integer::to_f64".into(),
                    return_type: Type::Float(crate::types::FloatType::F64),
                    arguments: vec![lowered],
                    span,
                }
            }
            (
                Type::Float(crate::types::FloatType::F64),
                Type::Float(crate::types::FloatType::F32),
            ) => HirExpression::CallNative {
                symbol: "core::float::to_f64".into(),
                return_type: Type::Float(crate::types::FloatType::F64),
                arguments: vec![lowered],
                span,
            },
            (Type::Integer(dst), Type::Bool) => HirExpression::If {
                condition: Box::new(lowered),
                then_branch: vec![HirStatement::Expression {
                    expression: HirExpression::Literal {
                        value: integer_literal(*dst, true),
                        span,
                    },
                    terminated: false,
                    span,
                }],
                else_branch: Some(Box::new(HirExpression::Block {
                    statements: vec![HirStatement::Expression {
                        expression: HirExpression::Literal {
                            value: integer_literal(*dst, false),
                            span,
                        },
                        terminated: false,
                        span,
                    }],
                    result_type: Type::Integer(*dst),
                    span,
                })),
                result_type: Type::Integer(*dst),
                span,
            },
            _ => return None,
        })
    }

    pub(super) fn lower_numeric_conversion(
        &mut self,
        target: &Type,
        required: &Type,
        member: &str,
        arguments: &'a [Expr],
        span: Span,
    ) -> Result<Option<HirExpression>, CompileError> {
        let Type::Named {
            name,
            arguments: trait_args,
        } = required
        else {
            return Ok(None);
        };
        let [source] = trait_args.as_slice() else {
            return Ok(None);
        };
        let [arg] = arguments else {
            return Ok(None);
        };
        let Some(trait_name) = rils_frontend::standard_library::builtin_trait_name(name) else {
            return Ok(None);
        };
        if trait_name == "From"
            && member == "from"
            && rils_builtins::numeric_from_supported(target, source)
        {
            let lowered = self.expression(arg)?;
            return Ok(self.lower_numeric_from_expr(target, source, lowered, span));
        }
        if trait_name == "TryFrom"
            && member == "try_from"
            && rils_builtins::numeric_try_from_error(target, source).is_some()
            && let Type::Integer(dst) = target
        {
            let suffix = match source {
                Type::Integer(_) => "try_from",
                Type::Float(crate::types::FloatType::F32) => "try_from_f32",
                Type::Float(crate::types::FloatType::F64) => "try_from_f64",
                _ => return Ok(None),
            };
            return Ok(Some(HirExpression::CallNative {
                symbol: format!("core::integer::{}::{suffix}", dst.name()),
                return_type: Type::Unknown,
                arguments: vec![self.expression(arg)?],
                span,
            }));
        }
        Ok(None)
    }

    pub(super) fn source_trait_callable(
        &self,
        target: &Type,
        required: &Type,
        member: &str,
    ) -> Option<MethodInfo> {
        let location = self
            .declaration_types
            .source_trait_method(target, required, member)?;
        self.trait_callables.get(&location).copied()
    }

    /// Resolve a trait-qualified associated call against the concrete receiver
    /// or inferred target type before considering a native fallback.
    pub(super) fn concrete_trait_associated_call(
        &mut self,
        call: &'a Expr,
        callee: &'a Expr,
        segments: &[String],
        arguments: &'a [Expr],
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some((member, owner)) = segments.split_last() else {
            return Ok(None);
        };
        let (owner_arguments, explicit) = match callee {
            Expr::GenericPath {
                owner_arguments,
                arguments,
                ..
            } => (owner_arguments.clone(), arguments.as_slice()),
            _ => (Vec::new(), &[][..]),
        };
        let required = self.signature_type(&Type::Named {
            name: owner.join("::"),
            arguments: owner_arguments,
        });
        if self
            .declaration_types
            .trait_receiver_mode(&required, member)
            .is_some()
        {
            let Some(receiver) = arguments
                .first()
                .and_then(|argument| self.expression_type(argument))
            else {
                return Ok(None);
            };
            if let Some((implementation, mode)) =
                self.declaration_types
                    .builtin_impl_method(&receiver, Some(&required), member)
            {
                let name = rils_frontend::builtin_impl_function_name(implementation, member);
                return self.declared_body_call(call, &name, mode).map(Some);
            }
            let target = match (
                self.declaration_types
                    .trait_receiver_mode(&required, member),
                receiver,
            ) {
                (
                    Some(
                        rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable,
                    ),
                    Type::Reference { inner, .. },
                ) => *inner,
                (_, receiver) => receiver,
            };
            if !self
                .declaration_types
                .is_nongeneric_trait_receiver(&required, member)
            {
                return Ok(None);
            }
            let Some(required) = self.declaration_types.trait_instance(&target, &required) else {
                return Ok(None);
            };
            let Some(callable) = self.source_trait_callable(&target, &required, member) else {
                return Ok(None);
            };
            let actual = arguments
                .iter()
                .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
                .collect::<Vec<_>>();
            let expected = self.expression_type(call);
            let function = self.instantiate_with_owner(
                callable.function,
                &actual,
                expected.as_ref(),
                explicit,
                Some(&target),
                call.span(),
            )?;
            return Ok(Some(HirExpression::Call {
                function,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        let Type::Named {
            name: trait_name, ..
        } = &required
        else {
            return Ok(None);
        };
        if self
            .declaration_types
            .trait_parameters(trait_name)
            .is_none()
        {
            return Ok(None);
        }
        let Some(result_ty) = self.expression_type(call) else {
            return Ok(None);
        };
        let target = if matches!(
            rils_frontend::standard_library::builtin_trait_name(trait_name),
            Some("TryFrom" | "FromStr")
        ) && let Type::Result(ok, _) = &result_ty
        {
            ok.as_ref().clone()
        } else {
            result_ty.clone()
        };
        if !target.is_type_witness() {
            return Ok(None);
        }
        let arg_types = arguments
            .iter()
            .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let candidates = self
            .declaration_types
            .associated_trait_call_candidates(&target, member, &arg_types, Some(&result_ty))
            .into_iter()
            .filter(|(_, candidate_trait, _)| {
                matches!(candidate_trait, Type::Named { name, .. } if name == trait_name
                || rils_frontend::standard_library::builtin_trait_name(name).is_some_and(|l| {
                    rils_frontend::standard_library::builtin_trait_name(trait_name) == Some(l)
                }))
            })
            .collect::<Vec<_>>();
        let [(resolved_target, resolved_trait, _)] = candidates.as_slice() else {
            return Ok(None);
        };
        if let Some(callable) = self.source_trait_callable(resolved_target, resolved_trait, member)
        {
            let function = self.instantiate_with_owner(
                callable.function,
                &arg_types,
                Some(&result_ty),
                explicit,
                Some(resolved_target),
                call.span(),
            )?;
            return Ok(Some(HirExpression::Call {
                function,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        if let Some((implementation, mode)) = self.declaration_types.builtin_impl_method(
            resolved_target,
            Some(resolved_trait),
            member,
        ) {
            let name = rils_frontend::builtin_impl_function_name(implementation, member);
            return self.declared_body_call(call, &name, mode).map(Some);
        }
        if let Some(expr) = self.lower_numeric_conversion(
            resolved_target,
            resolved_trait,
            member,
            arguments,
            call.span(),
        )? {
            return Ok(Some(expr));
        }
        if let Type::Named {
            name: resolved_trait_name,
            ..
        } = resolved_trait
            && let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
                resolved_target,
                resolved_trait_name,
                member,
            )
            .or_else(|| {
                let trait_name =
                    rils_frontend::standard_library::builtin_trait_name(resolved_trait_name)?;
                rils_builtins::builtin_member(trait_name, member)
                    .filter(|method| !method.required && method.native_bridge)
            })
            .and_then(|method| method.native_symbol)
        {
            return Ok(Some(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type: Type::Unknown,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        Ok(None)
    }

    /// Resolve a concrete owner associated trait call (such as `i64::from`,
    /// `f64::from`, `i16::try_from`, or `Vec::from` inside generic bodies).
    pub(super) fn concrete_associated_trait_call(
        &mut self,
        call: &'a Expr,
        callee: &'a Expr,
        segments: &[String],
        arguments: &'a [Expr],
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some((member, owner)) = segments.split_last().filter(|(_, owner)| !owner.is_empty())
        else {
            return Ok(None);
        };
        if arguments.is_empty() {
            return Ok(None);
        }
        let (owner_arguments, explicit) = match callee {
            Expr::GenericPath {
                owner_arguments,
                arguments,
                ..
            } => (owner_arguments.clone(), arguments.as_slice()),
            _ => (Vec::new(), &[][..]),
        };
        let mut owner_ty = self.signature_type(&Type::Named {
            name: owner.join("::"),
            arguments: owner_arguments,
        });
        if let Type::Named {
            name: owner_name,
            arguments: owner_args,
        } = &mut owner_ty
            && owner_args.is_empty()
        {
            if let Some(params) = self.declaration_types.type_parameter_names(owner_name) {
                owner_args.extend(
                    params
                        .into_iter()
                        .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                );
            } else if let Some(builtin) =
                rils_frontend::standard_library::builtin_named_declaration(owner_name)
            {
                owner_args.extend(
                    builtin
                        .type_parameters
                        .iter()
                        .map(|p| Type::Variable(format!("#owner:{owner_name}:{p}"))),
                );
            }
        }
        let arg_types = arguments
            .iter()
            .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let expected = self.expression_type(call);
        let candidates = self.declaration_types.associated_trait_call_candidates(
            &owner_ty,
            member,
            &arg_types,
            expected.as_ref(),
        );
        let [(resolved_target, resolved_trait, _)] = candidates.as_slice() else {
            return Ok(None);
        };
        if let Some(callable) = self.source_trait_callable(resolved_target, resolved_trait, member)
        {
            let function = self.instantiate_with_owner(
                callable.function,
                &arg_types,
                expected.as_ref(),
                explicit,
                Some(resolved_target),
                call.span(),
            )?;
            return Ok(Some(HirExpression::Call {
                function,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        if let Some((implementation, mode)) = self.declaration_types.builtin_impl_method(
            resolved_target,
            Some(resolved_trait),
            member,
        ) {
            let name = rils_frontend::builtin_impl_function_name(implementation, member);
            return self.declared_body_call(call, &name, mode).map(Some);
        }
        if let Some(expr) = self.lower_numeric_conversion(
            resolved_target,
            resolved_trait,
            member,
            arguments,
            call.span(),
        )? {
            return Ok(Some(expr));
        }
        if let Type::Named {
            name: resolved_trait_name,
            ..
        } = resolved_trait
            && let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
                resolved_target,
                resolved_trait_name,
                member,
            )
            .or_else(|| {
                let trait_name =
                    rils_frontend::standard_library::builtin_trait_name(resolved_trait_name)?;
                rils_builtins::builtin_member(trait_name, member)
                    .filter(|method| !method.required && method.native_bridge)
            })
            .and_then(|method| method.native_symbol)
        {
            return Ok(Some(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type: Type::Unknown,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        Ok(None)
    }

    pub(super) fn bound_receiver_method(
        &self,
        object: &Expr,
        member: &str,
    ) -> Result<Option<MethodInfo>, CompileError> {
        let Some(id) = self.expression_ids.get(object) else {
            return Ok(None);
        };
        let Some(mut raw) = self.typeck_results.expression_type(id) else {
            return Ok(None);
        };
        while let Type::Reference { inner, .. } = raw {
            raw = inner;
        }
        let bounds = match raw {
            Type::BoundVariable { bounds, .. } => bounds.as_slice(),
            Type::Variable(name) => self.type_bounds.get(name).map_or(&[][..], Vec::as_slice),
            _ => return Ok(None),
        };
        let target = self.signature_type(raw);
        let bounds = bounds
            .iter()
            .map(|bound| self.signature_type(bound))
            .collect::<Vec<_>>();
        let candidates = self
            .declaration_types
            .bound_member_candidates(&bounds, &target, member);
        if candidates.len() > 1 {
            return Err(CompileError::new(
                format!("method `{member}` is ambiguous; use a qualified trait path"),
                object.span(),
            ));
        }
        Ok(candidates
            .first()
            .and_then(|(owner_trait, _)| self.source_trait_callable(&target, owner_trait, member)))
    }
    pub(super) fn concrete_builtin_call(
        &self,
        object: &Expr,
        member: &str,
        arguments: &[Expr],
        call: &Expr,
    ) -> Option<rils_frontend::semantic::ResolvedCall> {
        let target = self.expression_type(object)?;
        if self.declaration_types.has_field(&target, member) {
            return None;
        }
        if let Some((implementation, receiver, trait_type)) = self
            .declaration_types
            .builtin_impl_method_with_trait(&target, None, member)
        {
            return Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation: implementation.into(),
                method: member.into(),
                receiver,
                target,
                trait_type,
            });
        }
        let (resolved_target, _) = self
            .declaration_types
            .resolve_member_target(&target, member);
        let target = &resolved_target;
        if let Some((implementation, receiver, trait_type)) = self
            .declaration_types
            .builtin_impl_method_with_trait(target, None, member)
        {
            return Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation: implementation.into(),
                method: member.into(),
                receiver,
                target: target.clone(),
                trait_type,
            });
        }
        let arg_types = arguments
            .iter()
            .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
            .collect::<Vec<_>>();
        let call_result = self.expression_type(call);
        let trait_candidates = self.declaration_types.member_call_candidates_with_result(
            target,
            member,
            &arg_types,
            call_result.as_ref(),
        );
        if let [(required, _)] = trait_candidates.as_slice()
            && let Some((implementation, receiver, trait_type)) = self
                .declaration_types
                .builtin_impl_method_with_trait(target, Some(required), member)
        {
            return Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation: implementation.into(),
                method: member.into(),
                receiver,
                target: target.clone(),
                trait_type,
            });
        }
        let is_declared = matches!(target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name));
        if !is_declared
            && let Some(declaration) =
                rils_frontend::standard_library::builtin_member_for_type(target, member)
        {
            let symbol = declaration.native_symbol?;
            return Some(rils_frontend::semantic::ResolvedCall::Native {
                symbol,
                receiver: declaration.receiver,
            });
        }
        let candidates: Vec<_> =
            rils_frontend::standard_library::native_trait_method_candidates(member, |owner| {
                self.declaration_types.implements_trait(target, owner)
            })
            .into_iter()
            .filter(|(_, decl)| !is_declared || (!decl.required && decl.native_bridge))
            .collect();
        let defaults =
            rils_frontend::standard_library::builtin_trait_default_candidates(member, |owner| {
                self.declaration_types.implements_trait(target, owner)
            });
        match (candidates.as_slice(), defaults.as_slice()) {
            ([(_, declaration)], []) => Some(rils_frontend::semantic::ResolvedCall::Native {
                symbol: declaration.native_symbol?,
                receiver: declaration.receiver,
            }),
            ([], [(trait_name, declaration)]) => {
                Some(rils_frontend::semantic::ResolvedCall::TraitDefault {
                    trait_name,
                    method: declaration.name,
                    receiver: declaration.receiver?,
                })
            }
            _ => None,
        }
    }
    pub(super) fn bound_associated_call(
        &mut self,
        call: &'a Expr,
        callee: &'a Expr,
        segments: &[String],
        arguments: &'a [Expr],
    ) -> Result<Option<HirExpression>, CompileError> {
        let [owner, member] = segments else {
            return Ok(None);
        };
        let Some(target) = self.type_bindings.get(owner).cloned() else {
            return Ok(None);
        };
        let bounds = self
            .type_bounds
            .get(owner)
            .into_iter()
            .flatten()
            .map(|bound| self.signature_type(bound))
            .collect::<Vec<_>>();
        let candidates = self
            .declaration_types
            .bound_member_candidates(&bounds, &target, member);
        let [
            (
                required @ Type::Named {
                    name: trait_name, ..
                },
                _,
            ),
        ] = candidates.as_slice()
        else {
            if candidates.is_empty() {
                return Ok(None);
            }
            return Err(CompileError::new(
                format!(
                    "associated function `{owner}::{member}` is ambiguous; use a qualified trait path"
                ),
                callee.span(),
            ));
        };
        if rils_frontend::standard_library::builtin_trait_name(trait_name) == Some("Default")
            && member == "default"
        {
            if !arguments.is_empty() {
                return Err(CompileError::new(
                    "Default::default takes no arguments",
                    call.span(),
                ));
            }
            return self.default_expression(&target, call.span()).map(Some);
        }
        if let Some(callable) = self.source_trait_callable(&target, required, member) {
            let actual = arguments
                .iter()
                .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
                .collect::<Vec<_>>();
            let expected = self.expression_type(call);
            let explicit = match callee {
                Expr::GenericPath { arguments, .. } => arguments.as_slice(),
                _ => &[],
            };
            let function = self.instantiate_with_owner(
                callable.function,
                &actual,
                expected.as_ref(),
                explicit,
                Some(&target),
                call.span(),
            )?;
            return Ok(Some(HirExpression::Call {
                function,
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        if let Some((implementation, receiver)) =
            self.declaration_types
                .builtin_impl_method(&target, Some(required), member)
        {
            let name = rils_frontend::builtin_impl_function_name(implementation, member);
            return self.declared_body_call(call, &name, receiver).map(Some);
        }
        if let Some(expr) =
            self.lower_numeric_conversion(&target, required, member, arguments, call.span())?
        {
            return Ok(Some(expr));
        }
        if let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
            &target, trait_name, member,
        )
        .or_else(|| {
            let trait_name = rils_frontend::standard_library::builtin_trait_name(trait_name)?;
            rils_builtins::builtin_member(trait_name, member)
                .filter(|method| !method.required && method.native_bridge)
        })
        .and_then(|method| method.native_symbol)
        {
            return Ok(Some(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type: self.resolve_native_return_type(symbol, Some(call)),
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument))
                    .collect::<Result<_, _>>()?,
                span: call.span(),
            }));
        }
        Err(CompileError::new(
            format!("no concrete implementation for `<{target} as {trait_name}>::{member}`"),
            call.span(),
        ))
    }

    pub(super) fn lower_try_expression(
        &mut self,
        operand: &'a Expr,
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        let operand_ty = self
            .expression_type(operand)
            .map(|ty| self.resolved_signature_type(&ty))
            .map(|ty| self.declaration_types.resolve_canonical(&ty));
        let return_ty = self
            .return_type
            .as_ref()
            .map(|ty| self.resolved_signature_type(ty))
            .map(|ty| self.declaration_types.resolve_canonical(&ty));

        let (ok_ty, err_in, full_return_ty) = match (operand_ty, return_ty) {
            (Some(Type::Option(some_ty)), Some(Type::Option(return_item_ty))) => {
                let scrutinee_type = Type::Option(some_ty.clone());
                let lowered_operand = self.expression(operand)?;
                let some_local = self.mutable.len();
                self.mutable.push(false);
                self.local_types.push((*some_ty).clone());
                let option_owner = self.nominal_type_id(
                    &rils_frontend::semantic::NominalOwner::Builtin("Option"),
                    span,
                )?;
                return Ok(HirExpression::Match {
                    value: Box::new(lowered_operand),
                    scrutinee_type,
                    arms: vec![
                        HirMatchArm {
                            pattern: HirPattern::Variant {
                                id: rils_frontend::semantic::VariantId {
                                    owner: option_owner,
                                    index: 1,
                                    native: Some(rils_builtins::SumBranch::Some),
                                },
                                fields: Some(vec![HirPattern::Binding(some_local)]),
                            },
                            guard: None,
                            expression: HirExpression::Local {
                                local: some_local,
                                span,
                            },
                            span,
                        },
                        HirMatchArm {
                            pattern: HirPattern::Variant {
                                id: rils_frontend::semantic::VariantId {
                                    owner: option_owner,
                                    index: 0,
                                    native: Some(rils_builtins::SumBranch::None),
                                },
                                fields: None,
                            },
                            guard: None,
                            expression: HirExpression::Block {
                                statements: vec![HirStatement::Return {
                                    value: Some(HirExpression::OptionNone {
                                        item_type: (*return_item_ty).clone(),
                                        span,
                                    }),
                                    span,
                                }],
                                result_type: (*some_ty).clone(),
                                span,
                            },
                            span,
                        },
                    ],
                    result_type: (*some_ty).clone(),
                    span,
                });
            }
            (Some(Type::Result(ok_ty, err_in)), Some(full_return_ty @ Type::Result(_, _))) => {
                (ok_ty, err_in, full_return_ty)
            }
            (Some(Type::Result(_, _)), Some(other))
                if !matches!(
                    other,
                    Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                ) =>
            {
                return Err(CompileError::new(
                    format!(
                        "the `?` operator can only be used on `Result` in a function that returns `Result`, found return type `{other}`"
                    ),
                    span,
                ));
            }
            (Some(Type::Option(_)), Some(other))
                if !matches!(
                    other,
                    Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                ) =>
            {
                return Err(CompileError::new(
                    format!(
                        "the `?` operator can only be used on `Option` in a function that returns `Option`, found return type `{other}`"
                    ),
                    span,
                ));
            }
            (Some(other), _)
                if !matches!(
                    other,
                    Type::Unknown | Type::Variable(_) | Type::BoundVariable { .. }
                ) =>
            {
                return Err(CompileError::new(
                    format!(
                        "the `?` operator can only be applied to `Result` or `Option`, found `{other}`"
                    ),
                    span,
                ));
            }
            _ => {
                return Ok(HirExpression::Try {
                    operand: Box::new(self.expression(operand)?),
                    span,
                });
            }
        };
        let Type::Result(_, ref err_out) = full_return_ty else {
            unreachable!();
        };
        let err_in = self.declaration_types.resolve_canonical(&err_in);
        let err_out = self.declaration_types.resolve_canonical(err_out);

        // Fast path: identical error types use the single-instruction `TryResult` opcode.
        if err_in == err_out || !err_in.is_concrete_type() || !err_out.is_concrete_type() {
            return Ok(HirExpression::Try {
                operand: Box::new(self.expression(operand)?),
                span,
            });
        }

        let scrutinee_type = Type::Result(ok_ty.clone(), Box::new(err_in.clone()));
        let lowered_operand = self.expression(operand)?;

        let ok_local = self.mutable.len();
        self.mutable.push(false);
        self.local_types.push((*ok_ty).clone());

        let err_local = self.mutable.len();
        self.mutable.push(false);
        self.local_types.push(err_in.clone());

        let err_expr = HirExpression::Local {
            local: err_local,
            span,
        };
        let from_trait = Type::Named {
            name: "core::convert::From".into(),
            arguments: vec![err_in.clone()],
        };
        let qualified_trait = self
            .declaration_types
            .trait_instance(&err_out, &from_trait)
            .unwrap_or(from_trait);

        let converted_err = if let Some((implementation, _)) = self
            .declaration_types
            .builtin_impl_method(&err_out, Some(&qualified_trait), "from")
        {
            let name = rils_frontend::builtin_impl_function_name(implementation, "from");
            let function = self.symbol_id(self.functions, &name).ok_or_else(|| {
                CompileError::unsupported(
                    format!("exported declaration `{name}` has no compiled body"),
                    span,
                )
            })?;
            let function = self.instantiate_function(
                function,
                std::slice::from_ref(&err_in),
                Some(&err_out),
                &[],
                span,
            )?;
            HirExpression::Call {
                function,
                arguments: vec![err_expr],
                span,
            }
        } else if let Some(callable) =
            self.source_trait_callable(&err_out, &qualified_trait, "from")
        {
            let function = self.instantiate_function(
                callable.function,
                std::slice::from_ref(&err_in),
                Some(&err_out),
                &[],
                span,
            )?;
            HirExpression::Call {
                function,
                arguments: vec![err_expr],
                span,
            }
        } else if let Some(numeric) =
            self.lower_numeric_from_expr(&err_out, &err_in, err_expr, span)
        {
            numeric
        } else {
            return Err(CompileError::new(
                format!(
                    "`?` cannot convert error type `{err_in}` into `{err_out}` (`{err_out}` does not implement `From<{err_in}>`)"
                ),
                span,
            ));
        };

        let result_owner = self.nominal_type_id(
            &rils_frontend::semantic::NominalOwner::Builtin("Result"),
            span,
        )?;
        Ok(HirExpression::Match {
            value: Box::new(lowered_operand),
            scrutinee_type,
            arms: vec![
                HirMatchArm {
                    pattern: HirPattern::Variant {
                        id: rils_frontend::semantic::VariantId {
                            owner: result_owner,
                            index: 0,
                            native: Some(rils_builtins::SumBranch::Ok),
                        },
                        fields: Some(vec![HirPattern::Binding(ok_local)]),
                    },
                    guard: None,
                    expression: HirExpression::Local {
                        local: ok_local,
                        span,
                    },
                    span,
                },
                HirMatchArm {
                    pattern: HirPattern::Variant {
                        id: rils_frontend::semantic::VariantId {
                            owner: result_owner,
                            index: 1,
                            native: Some(rils_builtins::SumBranch::Err),
                        },
                        fields: Some(vec![HirPattern::Binding(err_local)]),
                    },
                    guard: None,
                    expression: HirExpression::Block {
                        statements: vec![HirStatement::Return {
                            value: Some(HirExpression::ResultErr {
                                value: Box::new(converted_err),
                                result_type: full_return_ty,
                                span,
                            }),
                            span,
                        }],
                        result_type: (*ok_ty).clone(),
                        span,
                    },
                    span,
                },
            ],
            result_type: (*ok_ty).clone(),
            span,
        })
    }
}
