//! Single source of truth for built-in primitive `From` and `TryFrom` conversions.

use rils_syntax::types::{FloatType, IntegerType, Type};

/// Returns whether a primitive target type implements lossless `From<source>`
/// (excluding reflexive `From<T> for T`, which is supplied by the blanket impl).
pub fn numeric_from_supported(target: &Type, source: &Type) -> bool {
    use FloatType::*;
    use IntegerType::*;
    matches!(
        (target, source),
        (Type::Integer(_), Type::Bool)
            | (
                Type::Integer(U16 | U32 | U64 | U128 | Usize | I16 | I32 | I64 | I128 | Isize),
                Type::Integer(U8),
            )
            | (
                Type::Integer(I16 | I32 | I64 | I128 | Isize),
                Type::Integer(I8),
            )
            | (
                Type::Integer(U32 | U64 | U128 | Usize | I32 | I64 | I128 | Isize),
                Type::Integer(U16),
            )
            | (Type::Integer(I32 | I64 | I128 | Isize), Type::Integer(I16))
            | (Type::Integer(U64 | U128 | I64 | I128), Type::Integer(U32))
            | (Type::Integer(I64 | I128), Type::Integer(I32))
            | (Type::Integer(U128 | I128), Type::Integer(U64))
            | (Type::Integer(I128), Type::Integer(I64))
            | (Type::Float(F32), Type::Integer(I8 | I16 | U8 | U16))
            | (
                Type::Float(F64),
                Type::Integer(I8 | I16 | I32 | U8 | U16 | U32),
            )
            | (Type::Float(F64), Type::Float(F32))
    )
}

/// Returns the associated `TryFrom::Error` canonical path when a primitive target
/// implements fallible `TryFrom<source>`.
pub fn numeric_try_from_error(target: &Type, source: &Type) -> Option<&'static str> {
    match (target, source) {
        (Type::Integer(_), Type::Integer(_)) => Some("TryFromIntError"),
        (Type::Integer(_), Type::Float(_)) => Some("TryFromFloatError"),
        _ => None,
    }
}

/// Returns the non-reflexive primitive source types implementing `From<src>` for `target`.
pub fn numeric_from_sources(target: &Type) -> &'static [Type] {
    use FloatType::*;
    use IntegerType::*;
    match target {
        Type::Integer(I8 | U8) => &[Type::Bool],
        Type::Integer(I16) => &[Type::Bool, Type::Integer(I8), Type::Integer(U8)],
        Type::Integer(U16) => &[Type::Bool, Type::Integer(U8)],
        Type::Integer(I32 | Isize) => &[
            Type::Bool,
            Type::Integer(I8),
            Type::Integer(I16),
            Type::Integer(U8),
            Type::Integer(U16),
        ],
        Type::Integer(U32 | Usize) => &[Type::Bool, Type::Integer(U8), Type::Integer(U16)],
        Type::Integer(I64) => &[
            Type::Bool,
            Type::Integer(I8),
            Type::Integer(I16),
            Type::Integer(I32),
            Type::Integer(U8),
            Type::Integer(U16),
            Type::Integer(U32),
        ],
        Type::Integer(U64) => &[
            Type::Bool,
            Type::Integer(U8),
            Type::Integer(U16),
            Type::Integer(U32),
        ],
        Type::Integer(I128) => &[
            Type::Bool,
            Type::Integer(I8),
            Type::Integer(I16),
            Type::Integer(I32),
            Type::Integer(I64),
            Type::Integer(U8),
            Type::Integer(U16),
            Type::Integer(U32),
            Type::Integer(U64),
        ],
        Type::Integer(U128) => &[
            Type::Bool,
            Type::Integer(U8),
            Type::Integer(U16),
            Type::Integer(U32),
            Type::Integer(U64),
        ],
        Type::Float(F32) => &[
            Type::Integer(I8),
            Type::Integer(I16),
            Type::Integer(U8),
            Type::Integer(U16),
        ],
        Type::Float(F64) => &[
            Type::Integer(I8),
            Type::Integer(I16),
            Type::Integer(I32),
            Type::Integer(U8),
            Type::Integer(U16),
            Type::Integer(U32),
            Type::Float(F32),
        ],
        _ => &[],
    }
}

/// All primitive source types accepted by `TryFrom<src>` on any integer type.
pub const INTEGER_TRY_FROM_SOURCES: &[Type] = &[
    Type::Integer(IntegerType::I8),
    Type::Integer(IntegerType::I16),
    Type::Integer(IntegerType::I32),
    Type::Integer(IntegerType::I64),
    Type::Integer(IntegerType::I128),
    Type::Integer(IntegerType::Isize),
    Type::Integer(IntegerType::U8),
    Type::Integer(IntegerType::U16),
    Type::Integer(IntegerType::U32),
    Type::Integer(IntegerType::U64),
    Type::Integer(IntegerType::U128),
    Type::Integer(IntegerType::Usize),
    Type::Float(FloatType::F32),
    Type::Float(FloatType::F64),
];
