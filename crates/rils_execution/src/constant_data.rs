use crate::{Type, Value, runtime_builtins::NativeOwnedContext};
use rils_frontend::constant_data::{ConstantData, Scalar};
pub fn materialize(
    data: &ConstantData,
    ty: &Type,
    context: &NativeOwnedContext,
) -> Result<Value, String> {
    match (data, ty) {
        (ConstantData::Scalar(value), _) if value.ty() == *ty => Ok(scalar_value(value)),
        (ConstantData::Tuple(values), Type::Tuple(types)) if types.len() == values.len() => {
            let fields = values
                .iter()
                .zip(types)
                .map(|(v, t)| materialize(v, t, context))
                .collect::<Result<_, _>>()?;
            context.storage().construct_tuple(ty, fields)
        }
        (ConstantData::Array(values), Type::Array { element, length })
            if values.len() == *length =>
        {
            let fields = values
                .iter()
                .map(|v| materialize(v, element, context))
                .collect::<Result<_, _>>()?;
            context.storage().construct_array(ty, fields)
        }
        _ => Err(format!("invalid constant data for `{ty}`")),
    }
}
pub fn scalar_value(literal: &Scalar) -> Value {
    match literal {
        Scalar::Unit => Value::from(crate::value::native_unit()),
        Scalar::Bool(value) => Value::from(crate::value::native_bool(*value)),
        Scalar::I8(value) => Value::from(crate::numeric::native_i8(*value)),
        Scalar::I16(value) => Value::from(crate::numeric::native_i16(*value)),
        Scalar::I32(value) => Value::from(crate::numeric::native_i32(*value)),
        Scalar::I64(value) => Value::from(crate::numeric::native_i64(*value)),
        Scalar::I128(value) => Value::from(crate::numeric::native_i128(*value)),
        Scalar::Isize(value) => Value::from(crate::numeric::native_isize(*value)),
        Scalar::U8(value) => Value::from(crate::numeric::native_u8(*value)),
        Scalar::U16(value) => Value::from(crate::numeric::native_u16(*value)),
        Scalar::U32(value) => Value::from(crate::numeric::native_u32(*value)),
        Scalar::U64(value) => Value::from(crate::numeric::native_u64(*value)),
        Scalar::U128(value) => Value::from(crate::numeric::native_u128(*value)),
        Scalar::Usize(value) => Value::from(crate::numeric::native_usize(*value)),
        Scalar::F32(value) => Value::from(crate::value::native_f32(*value)),
        Scalar::F64(value) => Value::from(crate::value::native_f64(*value)),
        Scalar::Char(value) => Value::from(crate::value::native_char(*value)),
        Scalar::String(value) => Value::from(crate::value::native_string(value.clone())),
    }
}
