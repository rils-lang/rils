//! Unary operators: direct primitive fast path plus declared trait dispatch.
use super::*;

impl VirtualMachine<'_> {
    pub(super) fn unary_value(
        &mut self,
        operator: UnaryOp,
        value: Value,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let (trait_name, method) = rils_builtins::unary_operator_contract(operator)
            .ok_or_else(|| BytecodeError::new("dereference requires a place instruction", span))?;
        self.invoke_owned_trait(value, &Type::named(trait_name), method, vec![], span)?
            .ok_or_else(|| {
                BytecodeError::new(format!("no applicable `{trait_name}` implementation"), span)
            })
    }

    pub(super) fn numeric_unary_value(
        &self,
        operator: UnaryOp,
        value: Value,
        kind: MirNumericUnaryKind,
        span: Span,
    ) -> Result<Value, BytecodeError> {
        let mismatch = || BytecodeError::new("typed unary operand does not match its kind", span);
        let overflow = || BytecodeError::new("integer overflow", span);
        match (operator, kind) {
            (UnaryOp::Not, MirNumericUnaryKind::Bool) => {
                let raw = value.get_cloned::<bool>().map_err(|_| mismatch())?;
                Ok(Value::from(rils_execution::value::native_bool(!raw)))
            }
            (UnaryOp::Not, MirNumericUnaryKind::Integer(integer)) => {
                use crate::numeric::*;
                Ok(match integer {
                    IntegerType::I8 => native_i8(!i8_payload(&value).ok_or_else(mismatch)?).into(),
                    IntegerType::I16 => {
                        native_i16(!i16_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::I32 => {
                        native_i32(!i32_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::I64 => {
                        native_i64(!i64_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::I128 => {
                        native_i128(!i128_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::Isize => {
                        native_isize(!isize_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::U8 => native_u8(!u8_payload(&value).ok_or_else(mismatch)?).into(),
                    IntegerType::U16 => {
                        native_u16(!u16_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::U32 => {
                        native_u32(!u32_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::U64 => {
                        native_u64(!u64_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::U128 => {
                        native_u128(!u128_payload(&value).ok_or_else(mismatch)?).into()
                    }
                    IntegerType::Usize => {
                        native_usize(!usize_payload(&value).ok_or_else(mismatch)?).into()
                    }
                })
            }
            (UnaryOp::Negate, MirNumericUnaryKind::Integer(integer)) => {
                use crate::numeric::*;
                Ok(match integer {
                    IntegerType::I8 => native_i8(
                        i8_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::I16 => native_i16(
                        i16_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::I32 => native_i32(
                        i32_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::I64 => native_i64(
                        i64_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::I128 => native_i128(
                        i128_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::Isize => native_isize(
                        isize_payload(&value)
                            .ok_or_else(mismatch)?
                            .checked_neg()
                            .ok_or_else(overflow)?,
                    )
                    .into(),
                    IntegerType::U8
                    | IntegerType::U16
                    | IntegerType::U32
                    | IntegerType::U64
                    | IntegerType::U128
                    | IntegerType::Usize => return Err(mismatch()),
                })
            }
            (UnaryOp::Negate, MirNumericUnaryKind::Float(float)) => {
                use crate::numeric::*;
                Ok(match float {
                    FloatType::F32 => native_f32(-f32_payload(&value).ok_or_else(mismatch)?).into(),
                    FloatType::F64 => native_f64(-f64_payload(&value).ok_or_else(mismatch)?).into(),
                })
            }
            _ => Err(mismatch()),
        }
    }
}
