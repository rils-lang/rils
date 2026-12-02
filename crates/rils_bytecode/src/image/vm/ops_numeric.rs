//! Direct raw-pointer execution of typed integer, float, unary, and cast `VmOp`s.

use std::ptr;

use rils_stdlib::{
    arithmetic::{ArithmeticResult, PrimitiveArithmetic},
    stdlib::{float::Number as FloatNum, integer::Number as IntNum},
};

use crate::{
    ast::{BinaryOp, UnaryOp},
    mir::MirNumericUnaryKind,
    source::Span,
    types::{FloatType, IntegerType},
};

use super::super::BytecodeError;

#[inline(always)]
unsafe fn raw_int_binary<T>(
    base: *mut u8,
    dst_off: u32,
    left_off: u32,
    right_off: u32,
    op: BinaryOp,
    span: Span,
) -> Result<(), BytecodeError>
where
    T: Copy,
    IntNum<T>: PrimitiveArithmetic,
{
    let left = IntNum(unsafe { ptr::read(base.add(left_off as usize).cast::<T>()) });
    let right = IntNum(unsafe { ptr::read(base.add(right_off as usize).cast::<T>()) });
    match left
        .binary(op, right)
        .map_err(|msg| BytecodeError::new(msg, span))?
    {
        ArithmeticResult::Number(v) => unsafe {
            ptr::write(base.add(dst_off as usize).cast::<T>(), v.0);
        },
        ArithmeticResult::Bool(b) => unsafe {
            ptr::write(base.add(dst_off as usize).cast::<bool>(), b);
        },
    }
    Ok(())
}

#[inline(always)]
unsafe fn raw_float_binary<T>(
    base: *mut u8,
    dst_off: u32,
    left_off: u32,
    right_off: u32,
    op: BinaryOp,
    span: Span,
) -> Result<(), BytecodeError>
where
    T: Copy,
    FloatNum<T>: PrimitiveArithmetic,
{
    let left = FloatNum(unsafe { ptr::read(base.add(left_off as usize).cast::<T>()) });
    let right = FloatNum(unsafe { ptr::read(base.add(right_off as usize).cast::<T>()) });
    match left
        .binary(op, right)
        .map_err(|msg| BytecodeError::new(msg, span))?
    {
        ArithmeticResult::Number(v) => unsafe {
            ptr::write(base.add(dst_off as usize).cast::<T>(), v.0);
        },
        ArithmeticResult::Bool(b) => unsafe {
            ptr::write(base.add(dst_off as usize).cast::<bool>(), b);
        },
    }
    Ok(())
}

/// Executes a typed integer binary operation directly on linear frame bytes.
#[inline]
pub(super) unsafe fn exec_int_bin(
    base: *mut u8,
    dst_off: u32,
    left_off: u32,
    right_off: u32,
    op: BinaryOp,
    kind: IntegerType,
    span: Span,
) -> Result<(), BytecodeError> {
    match kind {
        IntegerType::I8 => unsafe {
            raw_int_binary::<i8>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::I16 => unsafe {
            raw_int_binary::<i16>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::I32 => unsafe {
            raw_int_binary::<i32>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::I64 => unsafe {
            raw_int_binary::<i64>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::I128 => unsafe {
            raw_int_binary::<i128>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::Isize => unsafe {
            raw_int_binary::<isize>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::U8 => unsafe {
            raw_int_binary::<u8>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::U16 => unsafe {
            raw_int_binary::<u16>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::U32 => unsafe {
            raw_int_binary::<u32>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::U64 => unsafe {
            raw_int_binary::<u64>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::U128 => unsafe {
            raw_int_binary::<u128>(base, dst_off, left_off, right_off, op, span)
        },
        IntegerType::Usize => unsafe {
            raw_int_binary::<usize>(base, dst_off, left_off, right_off, op, span)
        },
    }
}

/// Executes a typed floating-point binary operation directly on linear frame bytes.
#[inline]
pub(super) unsafe fn exec_float_bin(
    base: *mut u8,
    dst_off: u32,
    left_off: u32,
    right_off: u32,
    op: BinaryOp,
    kind: FloatType,
    span: Span,
) -> Result<(), BytecodeError> {
    match kind {
        FloatType::F32 => unsafe {
            raw_float_binary::<f32>(base, dst_off, left_off, right_off, op, span)
        },
        FloatType::F64 => unsafe {
            raw_float_binary::<f64>(base, dst_off, left_off, right_off, op, span)
        },
    }
}

/// Executes a typed `NumericUnary` (`-` or `!`) directly on linear frame bytes.
#[inline]
pub(super) unsafe fn exec_num_unary(
    base: *mut u8,
    dst_off: u32,
    src_off: u32,
    op: UnaryOp,
    kind: MirNumericUnaryKind,
    span: Span,
) -> Result<(), BytecodeError> {
    let src = unsafe { base.add(src_off as usize) };
    let dst = unsafe { base.add(dst_off as usize) };
    match (op, kind) {
        (UnaryOp::Not, MirNumericUnaryKind::Bool) => unsafe {
            let v = ptr::read(src.cast::<bool>());
            ptr::write(dst.cast::<bool>(), !v);
        },
        (UnaryOp::Not, MirNumericUnaryKind::Integer(int_ty)) => match int_ty {
            IntegerType::I8 => unsafe {
                ptr::write(dst.cast::<i8>(), !ptr::read(src.cast::<i8>()))
            },
            IntegerType::I16 => unsafe {
                ptr::write(dst.cast::<i16>(), !ptr::read(src.cast::<i16>()))
            },
            IntegerType::I32 => unsafe {
                ptr::write(dst.cast::<i32>(), !ptr::read(src.cast::<i32>()))
            },
            IntegerType::I64 => unsafe {
                ptr::write(dst.cast::<i64>(), !ptr::read(src.cast::<i64>()))
            },
            IntegerType::I128 => unsafe {
                ptr::write(dst.cast::<i128>(), !ptr::read(src.cast::<i128>()))
            },
            IntegerType::Isize => unsafe {
                ptr::write(dst.cast::<isize>(), !ptr::read(src.cast::<isize>()))
            },
            IntegerType::U8 => unsafe {
                ptr::write(dst.cast::<u8>(), !ptr::read(src.cast::<u8>()))
            },
            IntegerType::U16 => unsafe {
                ptr::write(dst.cast::<u16>(), !ptr::read(src.cast::<u16>()))
            },
            IntegerType::U32 => unsafe {
                ptr::write(dst.cast::<u32>(), !ptr::read(src.cast::<u32>()))
            },
            IntegerType::U64 => unsafe {
                ptr::write(dst.cast::<u64>(), !ptr::read(src.cast::<u64>()))
            },
            IntegerType::U128 => unsafe {
                ptr::write(dst.cast::<u128>(), !ptr::read(src.cast::<u128>()))
            },
            IntegerType::Usize => unsafe {
                ptr::write(dst.cast::<usize>(), !ptr::read(src.cast::<usize>()))
            },
        },
        (UnaryOp::Negate, MirNumericUnaryKind::Float(FloatType::F32)) => unsafe {
            ptr::write(dst.cast::<f32>(), -ptr::read(src.cast::<f32>()));
        },
        (UnaryOp::Negate, MirNumericUnaryKind::Float(FloatType::F64)) => unsafe {
            ptr::write(dst.cast::<f64>(), -ptr::read(src.cast::<f64>()));
        },
        (UnaryOp::Negate, MirNumericUnaryKind::Integer(int_ty)) => {
            macro_rules! neg_signed {
                ($ty:ty) => {{
                    let v = unsafe { ptr::read(src.cast::<$ty>()) };
                    let out = v
                        .checked_neg()
                        .ok_or_else(|| BytecodeError::new("integer overflow", span))?;
                    unsafe { ptr::write(dst.cast::<$ty>(), out) };
                }};
            }
            match int_ty {
                IntegerType::I8 => neg_signed!(i8),
                IntegerType::I16 => neg_signed!(i16),
                IntegerType::I32 => neg_signed!(i32),
                IntegerType::I64 => neg_signed!(i64),
                IntegerType::I128 => neg_signed!(i128),
                IntegerType::Isize => neg_signed!(isize),
                _ => {
                    return Err(BytecodeError::new(
                        "cannot negate an unsigned integer",
                        span,
                    ));
                }
            }
        }
        _ => {
            return Err(BytecodeError::new("invalid numeric unary operator", span));
        }
    }
    Ok(())
}

/// Executes a checked lossless integer cast directly on linear frame bytes.
#[inline]
pub(super) unsafe fn exec_int_cast(
    base: *mut u8,
    dst_off: u32,
    src_off: u32,
    from: IntegerType,
    target: IntegerType,
    span: Span,
) -> Result<(), BytecodeError> {
    if !from.can_cast_losslessly_to(target) {
        return Err(BytecodeError::new(
            format!(
                "cannot cast `{from}` to `{target}` because the target type cannot represent the source type's full range"
            ),
            span,
        ));
    }
    let src = unsafe { base.add(src_off as usize) };
    let dst = unsafe { base.add(dst_off as usize) };
    let err = || {
        BytecodeError::new(
            format!("cannot cast value from `{from}` to `{target}` without losing information"),
            span,
        )
    };
    let signed_val: Option<i128> = match from {
        IntegerType::I8 => Some(i128::from(unsafe { ptr::read(src.cast::<i8>()) })),
        IntegerType::I16 => Some(i128::from(unsafe { ptr::read(src.cast::<i16>()) })),
        IntegerType::I32 => Some(i128::from(unsafe { ptr::read(src.cast::<i32>()) })),
        IntegerType::I64 => Some(i128::from(unsafe { ptr::read(src.cast::<i64>()) })),
        IntegerType::I128 => Some(unsafe { ptr::read(src.cast::<i128>()) }),
        IntegerType::Isize => Some(unsafe { ptr::read(src.cast::<isize>()) } as i128),
        _ => None,
    };
    if let Some(v) = signed_val {
        match target {
            IntegerType::I8 => unsafe {
                ptr::write(dst.cast::<i8>(), i8::try_from(v).map_err(|_| err())?)
            },
            IntegerType::I16 => unsafe {
                ptr::write(dst.cast::<i16>(), i16::try_from(v).map_err(|_| err())?)
            },
            IntegerType::I32 => unsafe {
                ptr::write(dst.cast::<i32>(), i32::try_from(v).map_err(|_| err())?)
            },
            IntegerType::I64 => unsafe {
                ptr::write(dst.cast::<i64>(), i64::try_from(v).map_err(|_| err())?)
            },
            IntegerType::I128 => unsafe { ptr::write(dst.cast::<i128>(), v) },
            IntegerType::Isize => unsafe {
                ptr::write(dst.cast::<isize>(), isize::try_from(v).map_err(|_| err())?)
            },
            IntegerType::U8 => unsafe {
                ptr::write(dst.cast::<u8>(), u8::try_from(v).map_err(|_| err())?)
            },
            IntegerType::U16 => unsafe {
                ptr::write(dst.cast::<u16>(), u16::try_from(v).map_err(|_| err())?)
            },
            IntegerType::U32 => unsafe {
                ptr::write(dst.cast::<u32>(), u32::try_from(v).map_err(|_| err())?)
            },
            IntegerType::U64 => unsafe {
                ptr::write(dst.cast::<u64>(), u64::try_from(v).map_err(|_| err())?)
            },
            IntegerType::U128 => unsafe {
                ptr::write(dst.cast::<u128>(), u128::try_from(v).map_err(|_| err())?)
            },
            IntegerType::Usize => unsafe {
                ptr::write(dst.cast::<usize>(), usize::try_from(v).map_err(|_| err())?)
            },
        }
        return Ok(());
    }
    let uval: u128 = match from {
        IntegerType::U8 => u128::from(unsafe { ptr::read(src.cast::<u8>()) }),
        IntegerType::U16 => u128::from(unsafe { ptr::read(src.cast::<u16>()) }),
        IntegerType::U32 => u128::from(unsafe { ptr::read(src.cast::<u32>()) }),
        IntegerType::U64 => u128::from(unsafe { ptr::read(src.cast::<u64>()) }),
        IntegerType::U128 => unsafe { ptr::read(src.cast::<u128>()) },
        IntegerType::Usize => (unsafe { ptr::read(src.cast::<usize>()) }) as u128,
        _ => unreachable!(),
    };
    match target {
        IntegerType::I8 => unsafe {
            ptr::write(dst.cast::<i8>(), i8::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::I16 => unsafe {
            ptr::write(dst.cast::<i16>(), i16::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::I32 => unsafe {
            ptr::write(dst.cast::<i32>(), i32::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::I64 => unsafe {
            ptr::write(dst.cast::<i64>(), i64::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::I128 => unsafe {
            ptr::write(dst.cast::<i128>(), i128::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::Isize => unsafe {
            ptr::write(
                dst.cast::<isize>(),
                isize::try_from(uval).map_err(|_| err())?,
            )
        },
        IntegerType::U8 => unsafe {
            ptr::write(dst.cast::<u8>(), u8::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::U16 => unsafe {
            ptr::write(dst.cast::<u16>(), u16::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::U32 => unsafe {
            ptr::write(dst.cast::<u32>(), u32::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::U64 => unsafe {
            ptr::write(dst.cast::<u64>(), u64::try_from(uval).map_err(|_| err())?)
        },
        IntegerType::U128 => unsafe { ptr::write(dst.cast::<u128>(), uval) },
        IntegerType::Usize => unsafe {
            ptr::write(
                dst.cast::<usize>(),
                usize::try_from(uval).map_err(|_| err())?,
            )
        },
    }
    Ok(())
}
