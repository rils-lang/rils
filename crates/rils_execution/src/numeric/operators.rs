//! Generic execution bridge for standard-library arithmetic implementations.
use crate::{RilsHostType, Value, ast::BinaryOp, value::NativeObject};
use rils_stdlib::arithmetic::{ArithmeticResult, PrimitiveArithmetic};

pub(super) fn binary<T: PrimitiveArithmetic + RilsHostType + Copy>(
    left: &Value,
    operator: BinaryOp,
    right: &Value,
    output: impl FnOnce(T) -> NativeObject,
) -> Result<Value, String> {
    // The family declaration binds the result constructor once in generated code.
    // Arithmetic still executes the stdlib body, including its error checks.
    Ok(
        match operand::<T>(left)?.binary(operator, operand::<T>(right)?)? {
            ArithmeticResult::Number(value) => output(value).into(),
            ArithmeticResult::Bool(value) => crate::value::native_bool(value).into(),
        },
    )
}

fn operand<T: RilsHostType + Copy>(value: &Value) -> Result<T, String> {
    // Numeric dispatch has already checked both language types. Only the exact
    // declared Rust payload can skip projection; composed and reference-backed
    // operands retain the declaration's general, checked input mapping.
    if let Value::Native(object) = value
        && object.descriptor().is_rust_type::<T::Native>()
    {
        return object.with::<T::Native, _>(|value| *T::as_native_ref(value));
    }
    crate::runtime_builtins::input::copy(value)
}
