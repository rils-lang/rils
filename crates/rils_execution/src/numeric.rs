use crate::{FloatType, IntegerType, Type, ast::BinaryOp, value::Value};

mod float_methods;
pub(crate) mod native;
mod operators;

pub use native::float::{f32_payload, f64_payload, native_f32, native_f64};
pub use native::integer::{
    i8_payload, i16_payload, i32_payload, i64_payload, i128_payload, isize_payload, native_i8,
    native_i16, native_i32, native_i64, native_i128, native_isize, native_u8, native_u16,
    native_u32, native_u64, native_u128, native_usize, u8_payload, u16_payload, u32_payload,
    u64_payload, u128_payload, usize_payload,
};

pub fn cast_integer(value: Value, target: IntegerType) -> Result<Value, String> {
    let Some(Type::Integer(source_type)) = Type::of_value(&value) else {
        return Err(format!(
            "`as` expects an integer, found {}",
            value.type_name()
        ));
    };
    let source =
        crate::runtime_builtins::input::copy::<rils_stdlib::stdlib::integer::Integer>(&value)?;
    if !source_type.can_cast_losslessly_to(target) {
        return Err(format!(
            "cannot cast `{}` to `{target}` because the target type cannot represent the source type's full range",
            source_type
        ));
    }

    let converted = native::integer::convert_integer(&source, target);
    converted.map_err(|_| {
        format!(
            "cannot cast value from `{}` to `{target}` without losing information",
            source_type
        )
    })
}

pub fn execute_integer_intrinsic(
    symbol: &str,
    target: Option<IntegerType>,
    values: &[Value],
) -> Result<Value, String> {
    if target.is_none()
        && let Some(Value::Native(object)) = values.first()
        && matches!(object.descriptor().rils_type(), Type::Integer(_))
        && rils_builtins::INTEGER_INTRINSICS
            .iter()
            .any(|declaration| declaration.symbol == symbol)
        && let Some(result) = object.call(symbol, &values[1..])
    {
        return result;
    }
    native::integer::call(symbol, target, values)
        .unwrap_or_else(|| Err("unknown integer intrinsic or receiver type".into()))
}

pub fn execute_intrinsic(
    symbol: &str,
    target: Option<IntegerType>,
    values: &[Value],
) -> Result<Value, String> {
    if float_methods::handles(symbol) {
        if target.is_some() {
            return Err("float intrinsic cannot have an integer target".into());
        }
        return float_methods::execute(symbol, values);
    }
    execute_integer_intrinsic(symbol, target, values)
}

type IntrinsicCall = fn(&[Value]) -> Result<Value, String>;

pub(crate) fn link_intrinsic(symbol: &str, target: Option<IntegerType>) -> Option<IntrinsicCall> {
    native::integer::link(symbol, target).or_else(|| native::float::link(symbol))
}

pub fn binary(left: Value, operator: BinaryOp, right: Value) -> Result<Value, String> {
    let ty = Type::of_value(&left);
    if ty == Type::of_value(&right) {
        match ty {
            Some(Type::Integer(kind)) => {
                return native::integer::binary(kind, &left, operator, &right);
            }
            Some(Type::Float(kind)) => return native::float::binary(kind, &left, operator, &right),
            _ => {}
        }
    }
    Err(format!(
        "operator expects numbers of the same type, found {} and {}",
        left.type_name(),
        right.type_name()
    ))
}

/// Executes an integer operation whose operand type has already been proven by the compiler.
///
/// The VM still validates dynamic values at its trust boundary, but this avoids dispatching
/// across every numeric representation for each integer instruction.
#[inline]
pub fn integer_binary_typed(
    left: Value,
    integer: IntegerType,
    operator: BinaryOp,
    right: Value,
) -> Result<Value, String> {
    if Type::of_value(&left) != Some(Type::Integer(integer))
        || Type::of_value(&right) != Some(Type::Integer(integer))
    {
        return Err(format!(
            "typed integer operator expects {integer}, found {} and {}",
            left.type_name(),
            right.type_name()
        ));
    }
    native::integer::binary(integer, &left, operator, &right)
}

/// Executes a floating-point operation whose operand type has already been proven by the compiler.
#[inline]
pub fn float_binary_typed(
    left: Value,
    float: FloatType,
    operator: BinaryOp,
    right: Value,
) -> Result<Value, String> {
    if Type::of_value(&left) != Some(Type::Float(float))
        || Type::of_value(&right) != Some(Type::Float(float))
    {
        return Err(format!(
            "typed float operator expects {float}, found {} and {}",
            left.type_name(),
            right.type_name()
        ));
    }
    native::float::binary(float, &left, operator, &right)
}
