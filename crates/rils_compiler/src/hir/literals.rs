use super::*;

pub(super) fn lower_literal(value: &Literal) -> HirLiteral {
    let value = rils_frontend::concretize_numeric_literal(value, None, Span::default())
        .expect("pattern literal was checked");
    HirLiteral::from_literal(&value).expect("numeric literals are concrete")
}

pub(super) fn lower_expression_literal(
    value: &Literal,
    inferred: &Type,
    span: Span,
) -> Result<HirLiteral, CompileError> {
    let value = rils_frontend::concretize_numeric_literal(value, Some(inferred), span)
        .map_err(|error| CompileError::new(error.message, error.span))?;
    Ok(HirLiteral::from_literal(&value).expect("numeric literals are concrete"))
}

pub(super) fn statement_span(statement: &Stmt) -> Span {
    match statement {
        Stmt::Module { span, .. }
        | Stmt::Use { span, .. }
        | Stmt::Let { span, .. }
        | Stmt::Function { span, .. }
        | Stmt::Struct { span, .. }
        | Stmt::Enum { span, .. }
        | Stmt::TypeAlias { span, .. }
        | Stmt::Impl { span, .. }
        | Stmt::Trait { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. } => *span,
        Stmt::Expr { expression, .. } => expression.span(),
    }
}
