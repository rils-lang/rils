//! Lower native associated function values through ordinary typed HIR functions.
use super::*;

pub(super) type NativeFunctionInstances = HashMap<(&'static str, Type), FunctionId>;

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
                Expr::GenericPath { arguments, .. } => arguments.clone(),
                _ => Vec::new(),
            },
        });
        if matches!(&target, Type::Named { name, .. } if self.declaration_types.is_declared_type(name))
        {
            return None;
        }
        let owner = rils_frontend::standard_library::builtin_owner_name(&target)?;
        if rils_builtins::builtin(owner)?.kind == rils_builtins::BuiltinKind::Trait {
            return None;
        }
        rils_builtins::builtin_member(owner, member)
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
        let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = &signature
        else {
            return Err(CompileError::new(
                "native function value requires a fixed signature",
                span,
            ));
        };
        self.remember_concrete_type(&signature);
        self.remember_callback_types(
            symbol,
            &parameters.iter().cloned().map(Some).collect::<Vec<_>>(),
            span,
        )?;
        let key = (symbol, signature.clone());
        if let Some(function) = self.generated.native_instances.borrow().get(&key).copied() {
            return Ok(HirExpression::Function { function, span });
        }
        let function = self.generated.next_id.get();
        self.generated.next_id.set(function + 1);
        let count = parameters.len();
        let mut parameter_capabilities = vec![None; count];
        if let Some((declaration, receiver)) = rils_builtins::native_signature(symbol) {
            for &(index, kind) in declaration.parameter_capabilities {
                let slot = parameter_capabilities.get_mut(index + receiver).ok_or_else(|| CompileError::new("native function value signature does not match its callback declaration", span))?;
                *slot = Some(kind);
            }
        }
        let specialized_result =
            rils_frontend::standard_library::empty_native_self_factory_result_matches(
                symbol,
                return_type,
            ) || rils_builtins::requires_native_callback(symbol);
        let mut body = HirExpression::CallNative {
            symbol: symbol.to_owned(),
            return_type: specialized_result.then(|| *return_type.clone()),
            arguments: (0..count)
                .map(|local| HirExpression::Local { local, span })
                .collect(),
            span,
        };
        if rils_frontend::semantic::requires_storage_declaration(return_type) {
            body = HirExpression::ApplyStorage {
                value: Box::new(body),
                expected: *return_type.clone(),
                span,
            };
        }
        self.generated.functions.borrow_mut().push((
            function,
            HirFunction {
                capability: rils_frontend::semantic::CallableKind::Shared,
                parameter_capabilities,
                name: format!("<native {symbol}: {signature}>"),
                exported: false,
                parameter_count: count,
                parameter_types: parameters.iter().cloned().map(Some).collect(),
                return_type: Some(*return_type.clone()),
                capture_count: 0,
                local_count: count,
                local_mutability: vec![false; count],
                statements: vec![HirStatement::Return {
                    value: Some(body),
                    span,
                }],
                span,
            },
        ));
        self.generated
            .native_instances
            .borrow_mut()
            .insert(key, function);
        Ok(HirExpression::Function { function, span })
    }
}
