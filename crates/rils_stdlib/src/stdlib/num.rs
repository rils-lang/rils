//! Structured numeric conversion errors and shared range-checked conversion helpers.

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

#[decl_rils(core::num)]
mod try_from_int_error {
    /// An error returned when an integer conversion fails because the source value
    /// is outside the target integer type's representable range.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum TryFromIntError {
        /// The source value is less than the target integer type's minimum value.
        Underflow,
        /// The source value is greater than the target integer type's maximum value.
        Overflow,
    }
}

#[decl_rils(core::num)]
mod try_from_float_error {
    /// An error returned when converting a floating-point value to an integer fails.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum TryFromFloatError {
        /// The floating-point value is NaN.
        Nan,
        /// The floating-point value is positive or negative infinity.
        Infinite,
        /// The truncated value is outside the target integer type's representable range.
        OutOfRange,
    }
}

#[decl_rils(core::num)]
mod parse_int_error {
    /// An error returned when parsing an integer from a string slice fails.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ParseIntError {
        /// The input string was empty.
        Empty,
        /// An invalid digit was found in the string.
        InvalidDigit,
        /// The parsed integer is too large to fit in the target type.
        PosOverflow,
        /// The parsed integer is too small to fit in the target type.
        NegOverflow,
    }
}

#[decl_rils(core::num)]
mod parse_float_error {
    /// An error returned when parsing a floating-point number from a string slice fails.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ParseFloatError {
        /// The input string was empty.
        Empty,
        /// The input string is not a valid floating-point literal.
        Invalid,
    }
}

pub use parse_float_error::ParseFloatError;
pub use parse_int_error::ParseIntError;
pub use try_from_float_error::TryFromFloatError;
pub use try_from_int_error::TryFromIntError;

/// Parses a decimal integer from `text`, classifying empty, invalid-digit, and overflow errors.
#[inline]
pub fn parse_int<T>(text: &str) -> std::result::Result<T, ParseIntError>
where
    T: std::str::FromStr<Err = std::num::ParseIntError>,
{
    text.parse::<T>().map_err(|error| match error.kind() {
        std::num::IntErrorKind::Empty => ParseIntError::Empty,
        std::num::IntErrorKind::PosOverflow => ParseIntError::PosOverflow,
        std::num::IntErrorKind::NegOverflow => ParseIntError::NegOverflow,
        _ => ParseIntError::InvalidDigit,
    })
}

/// Parses a floating-point number from `text`, classifying empty vs invalid syntax errors.
#[inline]
pub fn parse_float<T>(text: &str) -> std::result::Result<T, ParseFloatError>
where
    T: std::str::FromStr<Err = std::num::ParseFloatError>,
{
    if text.is_empty() {
        return Err(ParseFloatError::Empty);
    }
    text.parse::<T>().map_err(|_| ParseFloatError::Invalid)
}

/// Exact IEEE-754 power of two `2^exp` for `exp <= 128`.
const fn pow2_f64(exp: u32) -> f64 {
    f64::from_bits(((1023 + exp) as u64) << 52)
}

/// Converts a signed integer to `T`, reporting underflow or overflow.
#[inline]
pub fn try_from_signed<T: TryFrom<i128>>(value: i128) -> std::result::Result<T, TryFromIntError> {
    T::try_from(value).map_err(|_| {
        if value < 0 {
            TryFromIntError::Underflow
        } else {
            TryFromIntError::Overflow
        }
    })
}

/// Converts an unsigned integer to `T`, reporting overflow when out of range.
#[inline]
pub fn try_from_unsigned<T: TryFrom<u128>>(value: u128) -> std::result::Result<T, TryFromIntError> {
    T::try_from(value).map_err(|_| TryFromIntError::Overflow)
}

/// Exact truncating float-to-integer conversion shared by the interpreter and VM.
pub trait FloatToInt: Copy {
    fn try_from_f64(value: f64) -> std::result::Result<Self, TryFromFloatError>;
}

macro_rules! impl_signed_float_to_int {
    ($($ty:ty),* $(,)?) => {$(
        impl FloatToInt for $ty {
            #[inline]
            fn try_from_f64(value: f64) -> std::result::Result<Self, TryFromFloatError> {
                if value.is_nan() {
                    return Err(TryFromFloatError::Nan);
                }
                if value.is_infinite() {
                    return Err(TryFromFloatError::Infinite);
                }
                let truncated = value.trunc();
                let upper = pow2_f64(<$ty>::BITS - 1);
                let lower = -upper;
                if truncated >= lower && truncated < upper {
                    Ok(truncated as $ty)
                } else {
                    Err(TryFromFloatError::OutOfRange)
                }
            }
        }
    )*};
}

macro_rules! impl_unsigned_float_to_int {
    ($($ty:ty),* $(,)?) => {$(
        impl FloatToInt for $ty {
            #[inline]
            fn try_from_f64(value: f64) -> std::result::Result<Self, TryFromFloatError> {
                if value.is_nan() {
                    return Err(TryFromFloatError::Nan);
                }
                if value.is_infinite() {
                    return Err(TryFromFloatError::Infinite);
                }
                let truncated = value.trunc();
                let upper = pow2_f64(<$ty>::BITS);
                if truncated >= 0.0 && truncated < upper {
                    Ok(truncated as $ty)
                } else {
                    Err(TryFromFloatError::OutOfRange)
                }
            }
        }
    )*};
}

impl_signed_float_to_int!(i8, i16, i32, i64, i128, isize);
impl_unsigned_float_to_int!(u8, u16, u32, u64, u128, usize);

fn is_named(ty: &Type, short: &str, qualified: &str) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == short || name == qualified)
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_named(ty, "TryFromIntError", "core::num::TryFromIntError")
        || is_named(ty, "TryFromFloatError", "core::num::TryFromFloatError")
        || is_named(ty, "ParseIntError", "core::num::ParseIntError")
        || is_named(ty, "ParseFloatError", "core::num::ParseFloatError")
}

fn format_try_from_int_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for TryFromIntError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for TryFromIntError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "Underflow",
        (FormatKind::Debug, 1) => "Overflow",
        (FormatKind::Display, 0) => "integer value is below target range",
        (FormatKind::Display, 1) => "integer value is above target range",
        _ => return Err("invalid TryFromIntError variant".into()),
    };
    Ok(formatter.write_str(text))
}

fn format_try_from_float_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for TryFromFloatError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for TryFromFloatError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "Nan",
        (FormatKind::Debug, 1) => "Infinite",
        (FormatKind::Debug, 2) => "OutOfRange",
        (FormatKind::Display, 0) => "cannot convert NaN to integer",
        (FormatKind::Display, 1) => "cannot convert infinite float to integer",
        (FormatKind::Display, 2) => "float value is outside target integer range",
        _ => return Err("invalid TryFromFloatError variant".into()),
    };
    Ok(formatter.write_str(text))
}

pub const NATIVE_FORMAT_TRY_FROM_INT_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "TryFromIntError",
                "core::num::TryFromIntError",
            )
        },
        format_try_from_int_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "TryFromIntError", "core::num::TryFromIntError"))
        .then(Vec::new)
    });

pub const NATIVE_FORMAT_TRY_FROM_FLOAT_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "TryFromFloatError",
                "core::num::TryFromFloatError",
            )
        },
        format_try_from_float_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "TryFromFloatError", "core::num::TryFromFloatError"))
        .then(Vec::new)
    });

fn format_parse_int_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for ParseIntError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for ParseIntError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "Empty",
        (FormatKind::Debug, 1) => "InvalidDigit",
        (FormatKind::Debug, 2) => "PosOverflow",
        (FormatKind::Debug, 3) => "NegOverflow",
        (FormatKind::Display, 0) => "cannot parse integer from empty string",
        (FormatKind::Display, 1) => "invalid digit found in string",
        (FormatKind::Display, 2) => "number too large to fit in target type",
        (FormatKind::Display, 3) => "number too small to fit in target type",
        _ => return Err("invalid ParseIntError variant".into()),
    };
    Ok(formatter.write_str(text))
}

fn format_parse_float_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for ParseFloatError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for ParseFloatError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "Empty",
        (FormatKind::Debug, 1) => "Invalid",
        (FormatKind::Display, 0) => "cannot parse float from empty string",
        (FormatKind::Display, 1) => "invalid float literal",
        _ => return Err("invalid ParseFloatError variant".into()),
    };
    Ok(formatter.write_str(text))
}

pub const NATIVE_FORMAT_PARSE_INT_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "ParseIntError",
                "core::num::ParseIntError",
            )
        },
        format_parse_int_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "ParseIntError", "core::num::ParseIntError"))
        .then(Vec::new)
    });

pub const NATIVE_FORMAT_PARSE_FLOAT_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "ParseFloatError",
                "core::num::ParseFloatError",
            )
        },
        format_parse_float_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "ParseFloatError", "core::num::ParseFloatError"))
        .then(Vec::new)
    });
