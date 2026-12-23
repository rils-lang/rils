//! Lower native associated function values through ordinary typed HIR functions.
use super::*;

pub(super) type NativeFunctionInstances = HashMap<(String, Type), FunctionId>;

impl FunctionLowerer<'_> {
    pub(super) fn native_associated_symbol(
        &self,
        segments: &[String],
        expression: &Expr,
    ) -> Option<&'static str> {
        let member = self.native_associated_member(segments, expression)?;
        (member.kind != rils_builtins::BuiltinMemberKind::Constant)
            .then_some(member.native_symbol)
            .flatten()
    }

    pub(super) fn native_associated_member(
        &self,
        segments: &[String],
        expression: &Expr,
    ) -> Option<&'static rils_builtins::BuiltinMember> {
        let (member, owner) = segments.split_last()?;
        if owner.is_empty() {
            return None;
        }
        let target = self.associated_owner_type(&Type::Named {
            name: owner.join("::"),
            arguments: match expression {
                Expr::GenericPath {
                    owner_arguments, ..
                } => owner_arguments.clone(),
                _ => Vec::new(),
            },
        });
        if !matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
            && let Some(owner) = rils_frontend::standard_library::builtin_owner_name(&target)
            && rils_builtins::builtin(owner)
                .is_some_and(|decl| decl.kind != rils_builtins::BuiltinKind::Trait)
            && let Some(found) = rils_builtins::builtin_member(owner, member)
        {
            return Some(found);
        }
        if !self.declaration_types.has_inherent_method(&target, member)
            && let Some(candidates) = self.declaration_types.member_candidates(&target, member)
        {
            let eligible = candidates
                .into_iter()
                .filter(|(_, result)| {
                    *result == rils_frontend::semantic::TraitObligation::Satisfied
                })
                .map(|(trait_type, _)| trait_type)
                .collect::<Vec<_>>();
            if let [
                trait_type @ Type::Named {
                    name: trait_name, ..
                },
            ] = eligible.as_slice()
                && self
                    .source_trait_callable(&target, trait_type, member)
                    .is_none()
                && let Some(canonical_trait) =
                    rils_frontend::standard_library::builtin_trait_name(trait_name)
            {
                return rils_builtins::builtin_member(canonical_trait, member)
                    .filter(|method| !method.required && method.native_bridge);
            }
        }
        None
    }

    pub(super) fn native_function_value(
        &self,
        symbol: &'static str,
        expression: &Expr,
    ) -> Result<HirExpression, CompileError> {
        let span = expression.span();
        let signature = self
            .expression_type(expression)
            .map(|ty| self.resolved_signature_type(&ty))
            .filter(Type::is_concrete_type)
            .ok_or_else(|| {
                CompileError::new(
                    "cannot infer the complete native function value signature",
                    span,
                )
            })?;
        let function = self.ensure_native_function_value(symbol, &signature, span)?;
        Ok(HirExpression::Function { function, span })
    }

    pub(super) fn ensure_native_function_value(
        &self,
        symbol: &str,
        signature: &Type,
        span: Span,
    ) -> Result<FunctionId, CompileError> {
        let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = signature
        else {
            return Err(CompileError::new(
                "native function value requires a fixed signature",
                span,
            ));
        };
        self.remember_callback_types(
            symbol,
            &parameters.iter().cloned().map(Some).collect::<Vec<_>>(),
            span,
        )?;
        let key = (symbol.to_owned(), signature.clone());
        if let Some(function) = self.generated.native_instances.borrow().get(&key).copied() {
            return Ok(function);
        }
        let count = parameters.len();
        let mut parameter_capabilities = vec![None; count];
        if let Some((declaration, receiver)) = rils_builtins::native_signature(symbol) {
            for &(index, kind) in declaration.parameter_capabilities {
                let slot = parameter_capabilities.get_mut(index + receiver).ok_or_else(|| CompileError::new("native function value signature does not match its callback declaration", span))?;
                *slot = Some(kind);
            }
        }
        let body = HirExpression::CallNative {
            symbol: symbol.to_owned(),
            return_type: *return_type.clone(),
            arguments: (0..count)
                .map(|local| HirExpression::Local { local, span })
                .collect(),
            span,
        };
        let function = self.emit_function_value(
            format!("<native {symbol}: {signature}>"),
            signature,
            parameter_capabilities,
            body,
            span,
        );
        self.generated
            .native_instances
            .borrow_mut()
            .insert(key, function);
        Ok(function)
    }
}
