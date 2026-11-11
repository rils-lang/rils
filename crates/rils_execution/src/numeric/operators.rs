//! Generic execution bridge for standard-library arithmetic implementations.
use super::native::NativeInput;
use crate::{Value, ast::BinaryOp};
use rils_stdlib::arithmetic::{ArithmeticResult, PrimitiveArithmetic};
use rils_stdlib::native::bridge::NativeOutput;

pub(super) fn binary<T: PrimitiveArithmetic + NativeInput + NativeOutput>(
    left: &Value,
    operator: BinaryOp,
    right: &Value,
) -> Result<Value, String> {
    match T::from_value(left)?.binary(operator, T::from_value(right)?)? {
        ArithmeticResult::Number(value) => crate::runtime_builtins::output::value(value),
        ArithmeticResult::Bool(value) => crate::runtime_builtins::output::value(value),
    }
}
