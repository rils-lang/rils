use super::*;

pub(super) fn lower_literal(value: &Literal) -> HirLiteral {
    match value {
        Literal::Unit => HirLiteral::Unit,
        Literal::Bool(value) => HirLiteral::Bool(*value),
        Literal::I8(value) => HirLiteral::I8(*value),
        Literal::I16(value) => HirLiteral::I16(*value),
        Literal::I32(value) => HirLiteral::I32(*value),
        Literal::I64(value) => HirLiteral::I64(*value),
        Literal::I128(value) => HirLiteral::I128(*value),
        Literal::Isize(value) => HirLiteral::Isize(*value),
        Literal::U8(value) => HirLiteral::U8(*value),
        Literal::U16(value) => HirLiteral::U16(*value),
        Literal::U32(value) => HirLiteral::U32(*value),
        Literal::U64(value) => HirLiteral::U64(*value),
        Literal::U128(value) => HirLiteral::U128(*value),
        Literal::Usize(value) => HirLiteral::Usize(*value),
        Literal::F32(value) => HirLiteral::F32(*value),
        Literal::F64(value) => HirLiteral::F64(*value),
        Literal::Char(value) => HirLiteral::Char(*value),
        Literal::Integer(value) => HirLiteral::I32(
            i32::try_from(*value).expect("unresolved integer literal must fit the i32 default"),
        ),
        Literal::Float(value) => HirLiteral::F64(*value),
        Literal::String(value) => HirLiteral::String(value.clone()),
    }
}

pub(super) fn lower_expression_literal(
    value: &Literal,
    inferred: &Type,
    span: Span,
) -> Result<HirLiteral, CompileError> {
    let overflow = |value: i128, ty: crate::types::IntegerType| {
        CompileError::new(
            format!("integer literal `{value}` is outside the `{ty}` range"),
            span,
        )
    };
    let Literal::Integer(value) = value else {
        if let Literal::Float(value) = value {
            return Ok(match inferred {
                Type::Float(crate::types::FloatType::F32) => HirLiteral::F32(*value as f32),
                _ => HirLiteral::F64(*value),
            });
        }
        return Ok(lower_literal(value));
    };
    let ty = match inferred {
        Type::Integer(ty) => *ty,
        _ => crate::types::IntegerType::I32,
    };
    macro_rules! signed {
        ($variant:ident, $type:ty) => {
            <$type>::try_from(*value)
                .map(HirLiteral::$variant)
                .map_err(|_| overflow(*value, ty))
        };
    }
    macro_rules! unsigned {
        ($variant:ident, $type:ty) => {
            <$type>::try_from(*value)
                .map(HirLiteral::$variant)
                .map_err(|_| overflow(*value, ty))
        };
    }
    match ty {
        crate::types::IntegerType::I8 => signed!(I8, i8),
        crate::types::IntegerType::I16 => signed!(I16, i16),
        crate::types::IntegerType::I32 => signed!(I32, i32),
        crate::types::IntegerType::I64 => signed!(I64, i64),
        crate::types::IntegerType::I128 => Ok(HirLiteral::I128(*value)),
        crate::types::IntegerType::Isize => signed!(Isize, isize),
        crate::types::IntegerType::U8 => unsigned!(U8, u8),
        crate::types::IntegerType::U16 => unsigned!(U16, u16),
        crate::types::IntegerType::U32 => unsigned!(U32, u32),
        crate::types::IntegerType::U64 => unsigned!(U64, u64),
        crate::types::IntegerType::U128 => unsigned!(U128, u128),
        crate::types::IntegerType::Usize => unsigned!(Usize, usize),
    }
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
