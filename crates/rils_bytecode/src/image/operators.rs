use crate::{ast::BinaryOp, source::Span, value::Value};

use super::BytecodeError;

pub(super) fn binary(
    left: Value,
    operator: BinaryOp,
    right: Value,
    span: Span,
) -> Result<Value, BytecodeError> {
    crate::numeric::binary(left, operator, right)
        .map_err(|message| BytecodeError::new(message, span))
}
