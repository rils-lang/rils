//! Lower function, constant and variant paths after lexical resolution.
use super::*;

impl FunctionLowerer<'_> {
    pub(super) fn path_expression(
        &mut self,
        expression: &Expr,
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
        if let [name] = segments
            && let Some(local) = self.value_local(name, span)
        {
            return Ok(HirExpression::Local { local, span });
        }
        let segments = self.resolve_self_path(segments);
        if let Some(member) = self.native_associated_member(&segments, expression)
            && member.kind == rils_builtins::BuiltinMemberKind::Constant
            && let Some(symbol) = member.native_symbol
        {
            return Ok(HirExpression::CallNative {
                symbol: symbol.into(),
                return_type: None,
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
