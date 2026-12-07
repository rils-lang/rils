//! Resolve associated calls against an instance's declared generic constraints.
use super::*;

impl<'a> FunctionLowerer<'a> {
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
    /// before considering a native fallback. This also handles trait aliases
    /// and calls from an instantiated generic body.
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
        let Some(receiver) = arguments
            .first()
            .and_then(|argument| self.expression_type(argument))
        else {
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
                Some(rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable),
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
        Ok(Some(HirExpression::Call {
            function,
            arguments: arguments
                .iter()
                .map(|argument| self.expression(argument))
                .collect::<Result<_, _>>()?,
            span: call.span(),
        }))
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
    ) -> Option<rils_frontend::semantic::ResolvedCall> {
        let target = self.expression_type(object)?;
        if self.declaration_types.has_field(&target, member) {
            return None;
        }
        if let Some((implementation, receiver)) = self
            .declaration_types
            .builtin_impl_method(&target, None, member)
        {
            return Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation: implementation.into(),
                method: member.into(),
                receiver,
                target,
            });
        }
        let (resolved_target, _) = self
            .declaration_types
            .resolve_member_target(&target, member);
        let target = &resolved_target;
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
            return self
                .direct_function_call(callable.function, call, callee, arguments)
                .map(Some);
        }
        if let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
            &target, trait_name, member,
        )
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
}
