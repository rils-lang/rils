//! Generic execution bridge for standard-library arithmetic implementations.
use crate::{Value, ast::BinaryOp};
use rils_stdlib::arithmetic::{ArithmeticResult, PrimitiveArithmetic};
use rils_stdlib::native::bridge::NativeOutput;

pub(super) fn binary<T: PrimitiveArithmetic + crate::RilsHostType + Copy + NativeOutput>(
    left: &Value,
    operator: BinaryOp,
    right: &Value,
) -> Result<Value, String> {
    match crate::runtime_builtins::input::copy::<T>(left)?
        .binary(operator, crate::runtime_builtins::input::copy::<T>(right)?)?
    {
        ArithmeticResult::Number(value) => crate::runtime_builtins::output::value(value),
        ArithmeticResult::Bool(value) => crate::runtime_builtins::output::value(value),
    }
}
