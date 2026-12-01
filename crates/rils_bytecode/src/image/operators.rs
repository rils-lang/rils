use crate::{ast::BinaryOp, source::Span, types::Type, value::Value};

use super::BytecodeError;

pub(super) fn condition_value(value: &Value, span: Span) -> Result<bool, BytecodeError> {
    match Type::of_value(value) {
        Some(Type::Unit) => Err(BytecodeError::new(
            "`()` cannot be used as a condition",
            span,
        )),
        Some(Type::Option(_)) => Err(BytecodeError::new(
            "Option cannot be used as a condition",
            span,
        )),
        _ => Ok(value.is_truthy()),
    }
}

pub(super) fn binary(
    left: Value,
    operator: BinaryOp,
    right: Value,
    span: Span,
) -> Result<Value, BytecodeError> {
    crate::numeric::binary(left, operator, right)
        .map_err(|message| BytecodeError::new(message, span))
}
