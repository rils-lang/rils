//! Resolve associated calls against an instance's declared generic constraints.
use super::*;

impl FunctionLowerer<'_> {
    /// Resolve a trait-qualified associated call against the concrete receiver
    /// before considering a native fallback. This also handles trait aliases
    /// and calls from an instantiated generic body.
    pub(super) fn concrete_trait_associated_call(
        &mut self,
        call: &Expr,
        segments: &[String],
        arguments: &[Expr],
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
        let required = self.signature_type(&Type::named(owner.join("::")));
        if let Some((implementation, mode)) =
            self.declaration_types
                .builtin_impl_method(&receiver, Some(&required), member)
        {
            let name = rils_frontend::builtin_impl_function_name(implementation, member);
            return self.declared_body_call(call, &name, mode).map(Some);
        }
        let target = match receiver {
            Type::Reference { inner, .. } => *inner,
            target => target,
        };
        let Type::Named {
            name: owner_name, ..
        } = &target
        else {
            return Ok(None);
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
        let Some(template) = self
            .declaration_types
            .trait_implementation_template(&target, &required)
        else {
            return Ok(None);
        };
        let Some(callable) = self
            .trait_callables
            .get(&(owner_name.clone(), template.to_string(), member.clone()))
            .copied()
        else {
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
            &[],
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
        let Type::Named { name: owner, .. } = &target else {
            return Ok(None);
        };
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
            .and_then(|(owner_trait, _)| {
                let template = self
                    .declaration_types
                    .trait_implementation_template(&target, owner_trait)
                    .unwrap_or_else(|| owner_trait.clone());
                self.trait_callables
                    .get(&(owner.clone(), template.to_string(), member.to_owned()))
            })
            .copied())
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
        let target = match &target {
            Type::Reference { inner, .. } => inner.as_ref(),
            target => target,
        };
        if matches!(target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return None;
        }
        if let Some(declaration) =
            rils_frontend::standard_library::builtin_member_for_type(target, member)
        {
            let symbol = declaration.native_symbol?;
            return Some(rils_frontend::semantic::ResolvedCall::Native {
                symbol,
                receiver: declaration.receiver,
            });
        }
        let candidates =
            rils_frontend::standard_library::native_trait_method_candidates(member, |owner| {
                self.declaration_types.implements_trait(target, owner)
            });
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
        call: &Expr,
        callee: &Expr,
        segments: &[String],
        arguments: &[Expr],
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
        let template = self
            .declaration_types
            .trait_implementation_template(&target, required)
            .unwrap_or_else(|| required.clone())
            .to_string();
        if let Type::Named { name, .. } = &target
            && let Some(callable) =
                self.trait_callables
                    .get(&(name.clone(), template, member.clone()))
        {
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
                return_type: self.expression_type(call),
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
