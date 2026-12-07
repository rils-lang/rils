//! Lower function, constant and variant paths after lexical resolution.
use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn path_expression(
        &mut self,
        expression: &'a Expr,
        expression_id: rils_frontend::ExprId,
        segments: &[String],
        span: Span,
    ) -> Result<HirExpression, CompileError> {
        if let Expr::Path { .. } = expression
            && segments.len() > 1
            && let Some(name) = segments.last()
            && let Some(local) = self.module_local(Span::in_source(
                span.source,
                span.end.saturating_sub(name.len()),
                span.end,
            ))
        {
            return Ok(HirExpression::Local { local, span });
        }
        if let [name] = segments {
            match self.lookup_binding(name) {
                Some(ScopedBinding::Local(local)) => {
                    return Ok(HirExpression::Local { local, span });
                }
                Some(ScopedBinding::GuardRef(local)) => {
                    return Ok(HirExpression::Place {
                        place: HirPlace {
                            local,
                            projections: vec![HirProjection::Deref],
                        },
                        span,
                    });
                }
                Some(ScopedBinding::DirectFunction(function)) => {
                    return Ok(HirExpression::Function { function, span });
                }
                Some(ScopedBinding::GenericTemplate(template)) => {
                    return self.local_generic_value(&template, expression);
                }
                None => {
                    if let Some(local) = self.module_local(span) {
                        return Ok(HirExpression::Local { local, span });
                    }
                }
            }
        }
        let segments = self.resolve_self_path(segments);
        if let Some(member) = self.native_associated_member(&segments, expression)
            && member.kind == rils_builtins::BuiltinMemberKind::Constant
            && let Some(symbol) = member.native_symbol
        {
            let return_type = self.resolve_native_return_type(symbol, Some(expression));
            return Ok(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type,
                arguments: Vec::new(),
                span,
            });
        }
        if let Some(callable) = self.resolved_value(expression_id) {
            return self.function_value(callable.function, expression);
        }
        if let Some(value) = self.builtin_impl_value(expression)? {
            return Ok(value);
        }
        if let Some(symbol) = self.native_associated_symbol(&segments, expression) {
            return self.native_function_value(symbol, expression);
        }
        let (type_id, variant) = self.enum_variant_path(&segments, span)?;
        if matches!(&self.type_definitions[type_id], HirTypeDefinition::Enum { variants, .. }
            if variants.iter().any(|entry| matches!(entry, EnumVariant::Tuple { name, .. } if name == &variant)))
        {
            return self.variant_constructor_value(expression, type_id, variant, span);
        }
        Ok(HirExpression::ConstructUnitVariant {
            type_id,
            expected: self.constructor_type(expression, type_id)?,
            variant,
            span,
        })
    }
}
