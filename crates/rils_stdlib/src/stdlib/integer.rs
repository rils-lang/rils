//! Native implementations for the built-in integer types.

use rils_stdlib_macros::decl_rils;

use super::{
    num::{
        FloatToInt, ParseIntError, TryFromFloatError, TryFromIntError, parse_int, try_from_signed,
        try_from_unsigned,
    },
    prelude::{Option, Result},
};

mod format;
pub use format::{NativeFormat, requirements as format_requirements};

/// A value from any Rils integer primitive, used by `try_from`.
#[derive(Clone, Copy)]
pub enum Integer {
    Signed(i128, &'static str),
    Unsigned(u128, &'static str),
}

fn try_convert<T>(value: &Integer) -> std::result::Result<T, TryFromIntError>
where
    T: TryFrom<i128> + TryFrom<u128>,
{
    match value {
        Integer::Signed(value, _) => try_from_signed(*value),
        Integer::Unsigned(value, _) => try_from_unsigned(*value),
    }
}

trait IntegerMagnitude: Copy {
    fn checked_abs(self) -> std::option::Option<Self>;
    fn saturating_abs(self) -> Self;
    fn overflowing_abs(self) -> (Self, bool);
    fn saturating_neg(self) -> Self;
}

macro_rules! signed_magnitude {
    ($($ty:ty),* $(,)?) => {$(
        impl IntegerMagnitude for $ty {
            fn checked_abs(self) -> std::option::Option<Self> { self.checked_abs() }
            fn saturating_abs(self) -> Self { self.saturating_abs() }
            fn overflowing_abs(self) -> (Self, bool) { self.overflowing_abs() }
            fn saturating_neg(self) -> Self { self.saturating_neg() }
        }
    )*};
}

macro_rules! unsigned_magnitude {
    ($($ty:ty),* $(,)?) => {$(
        impl IntegerMagnitude for $ty {
            fn checked_abs(self) -> std::option::Option<Self> { Some(self) }
            fn saturating_abs(self) -> Self { self }
            fn overflowing_abs(self) -> (Self, bool) { (self, false) }
            fn saturating_neg(self) -> Self { 0 }
        }
    )*};
}

signed_magnitude!(i8, i16, i32, i64, i128, isize);
unsigned_magnitude!(u8, u16, u32, u64, u128, usize);

#[decl_rils(core::integer)]
mod native {
    use super::{
        FloatToInt, Integer, IntegerMagnitude, Option, ParseIntError, Result, TryFromFloatError,
        TryFromIntError, parse_int,
    };

    #[rils_impl(Clone, Copy, Eq, PartialEq, PartialOrd, Ord, Hash)]
    primitive_integer_family!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize,
    );

    #[rils_impl]
    impl<TNum> ::core::ops::Add for Number<TNum> {
        type Output = Self;
        /// Adds two integers, reporting overflow.
        fn add(self, rhs: Self) -> Self {
            match self.0.checked_add(rhs.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Sub for Number<TNum> {
        type Output = Self;
        /// Subtracts two integers, reporting overflow.
        fn sub(self, rhs: Self) -> Self {
            match self.0.checked_sub(rhs.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Mul for Number<TNum> {
        type Output = Self;
        /// Multiplies two integers, reporting overflow.
        fn mul(self, rhs: Self) -> Self {
            match self.0.checked_mul(rhs.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Div for Number<TNum> {
        type Output = Self;
        /// Divides two integers, reporting zero divisors and overflow.
        fn div(self, rhs: Self) -> Self {
            if rhs.0 == 0 {
                panic!("division by zero");
            }
            match self.0.checked_div(rhs.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Rem for Number<TNum> {
        type Output = Self;
        /// Returns the remainder, reporting zero divisors and overflow.
        fn rem(self, rhs: Self) -> Self {
            if rhs.0 == 0 {
                panic!("division by zero");
            }
            match self.0.checked_rem(rhs.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    #[rils_instances(i8, i16, i32, i64, i128, isize)]
    impl<TNum> ::core::ops::Neg for Number<TNum> {
        type Output = Self;
        /// Negates a signed integer, reporting overflow.
        fn neg(self) -> Self {
            match self.0.checked_neg() {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Not for Number<TNum> {
        type Output = Self;
        /// Inverts every bit of this integer.
        fn not(self) -> Self {
            Self(!self.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::BitAnd for Number<TNum> {
        type Output = Self;
        /// Computes the bitwise AND of two integers.
        fn bitand(self, rhs: Self) -> Self {
            Self(self.0 & rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::BitOr for Number<TNum> {
        type Output = Self;
        /// Computes the bitwise OR of two integers.
        fn bitor(self, rhs: Self) -> Self {
            Self(self.0 | rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::BitXor for Number<TNum> {
        type Output = Self;
        /// Computes the bitwise XOR of two integers.
        fn bitxor(self, rhs: Self) -> Self {
            Self(self.0 ^ rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Shl<u32> for Number<TNum> {
        type Output = Self;
        /// Shifts bits left, reporting overflow when `rhs` is at least the bit width.
        fn shl(self, rhs: u32) -> Self {
            match self.0.checked_shl(rhs) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Shr<u32> for Number<TNum> {
        type Output = Self;
        /// Shifts bits right (arithmetic for signed, logical for unsigned), reporting overflow when `rhs` is at least the bit width.
        fn shr(self, rhs: u32) -> Self {
            match self.0.checked_shr(rhs) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
    }

    impl<TNum> rils_stdlib::arithmetic::PrimitiveArithmetic for Number<TNum> {
        #[allow(clippy::unnecessary_fallible_conversions, clippy::useless_conversion)]
        fn binary(
            self,
            operator: rils_syntax::ast::BinaryOp,
            right: Self,
        ) -> std::result::Result<rils_stdlib::arithmetic::ArithmeticResult<Self>, std::string::String>
        {
            use rils_stdlib::arithmetic::ArithmeticResult;
            use rils_syntax::ast::BinaryOp::*;
            Ok(match operator {
                Add => ArithmeticResult::Number(self.__rils_try_Add_add(right)?),
                Subtract => ArithmeticResult::Number(self.__rils_try_Sub_sub(right)?),
                Multiply => ArithmeticResult::Number(self.__rils_try_Mul_mul(right)?),
                Divide => ArithmeticResult::Number(self.__rils_try_Div_div(right)?),
                Remainder => ArithmeticResult::Number(self.__rils_try_Rem_rem(right)?),
                BitAnd => ArithmeticResult::Number(Self(self.0 & right.0)),
                BitOr => ArithmeticResult::Number(Self(self.0 | right.0)),
                BitXor => ArithmeticResult::Number(Self(self.0 ^ right.0)),
                ShiftLeft => {
                    let shift = u32::try_from(right.0)
                        .map_err(|_| std::string::String::from("integer overflow"))?;
                    ArithmeticResult::Number(self.__rils_try_Shl_shl(shift)?)
                }
                ShiftRight => {
                    let shift = u32::try_from(right.0)
                        .map_err(|_| std::string::String::from("integer overflow"))?;
                    ArithmeticResult::Number(self.__rils_try_Shr_shr(shift)?)
                }
                Greater => ArithmeticResult::Bool(::core::cmp::PartialOrd::gt(&self.0, &right.0)),
                GreaterEqual => {
                    ArithmeticResult::Bool(::core::cmp::PartialOrd::ge(&self.0, &right.0))
                }
                Less => ArithmeticResult::Bool(::core::cmp::PartialOrd::lt(&self.0, &right.0)),
                LessEqual => ArithmeticResult::Bool(::core::cmp::PartialOrd::le(&self.0, &right.0)),
                Equal => ArithmeticResult::Bool(::core::cmp::PartialEq::eq(&self.0, &right.0)),
                NotEqual => ArithmeticResult::Bool(::core::cmp::PartialEq::ne(&self.0, &right.0)),
            })
        }
    }

    #[rils_impl]
    impl<TNum: Default> Default for Number<TNum> {
        /// Returns zero with this integer type's width and signedness.
        fn default() -> Self {
            Self(TNum::default())
        }
    }

    #[rils_impl]
    impl<TNum> ::core::str::FromStr for Number<TNum> {
        type Err = ParseIntError;

        /// Parses a decimal integer from a string slice.
        fn from_str(s: &str) -> std::result::Result<Self, ParseIntError> {
            parse_int::<TNum>(s).map(Self)
        }
    }

    #[allow(non_snake_case)]
    impl<TNum> Number<TNum> {
        fn optional(value: std::option::Option<TNum>) -> Option<Self> {
            match value {
                Some(value) => Option::Some(Self(value)),
                None => Option::None,
            }
        }

        fn overflowed((value, overflowed): (TNum, bool)) -> (Self, bool) {
            (Self(value), overflowed)
        }

        /// Converts an integer when its value is representable by the target type.
        #[export_rils]
        pub fn try_from(value: Integer) -> Result<Self, TryFromIntError> {
            match super::try_convert::<TNum>(&value) {
                Ok(value) => Result::Ok(Self(value)),
                Err(error) => Result::Err(error),
            }
        }

        /// Converts an f32 by truncating toward zero, rejecting NaN, infinities, and out-of-range values.
        #[export_rils]
        pub fn try_from_f32(value: f32) -> Result<Self, TryFromFloatError> {
            match <TNum as FloatToInt>::try_from_f64(value as f64) {
                Ok(value) => Result::Ok(Self(value)),
                Err(error) => Result::Err(error),
            }
        }

        /// Converts an f64 by truncating toward zero, rejecting NaN, infinities, and out-of-range values.
        #[export_rils]
        pub fn try_from_f64(value: f64) -> Result<Self, TryFromFloatError> {
            match <TNum as FloatToInt>::try_from_f64(value) {
                Ok(value) => Result::Ok(Self(value)),
                Err(error) => Result::Err(error),
            }
        }

        /// Converts to f32, allowing IEEE-754 precision rounding.
        #[export_rils]
        pub fn to_f32(self) -> f32 {
            self.0 as f32
        }
        /// Converts to f64, allowing IEEE-754 precision rounding.
        #[export_rils]
        pub fn to_f64(self) -> f64 {
            self.0 as f64
        }

        /// Returns None on overflow.
        #[export_rils]
        pub fn checked_add(self, other: Self) -> Option<Self> {
            Self::optional(self.0.checked_add(other.0))
        }
        /// Returns None on overflow.
        #[export_rils]
        pub fn checked_sub(self, other: Self) -> Option<Self> {
            Self::optional(self.0.checked_sub(other.0))
        }
        /// Returns None on overflow.
        #[export_rils]
        pub fn checked_mul(self, other: Self) -> Option<Self> {
            Self::optional(self.0.checked_mul(other.0))
        }
        /// Returns None on division failure or overflow.
        #[export_rils]
        pub fn checked_div(self, other: Self) -> Option<Self> {
            Self::optional(self.0.checked_div(other.0))
        }
        /// Returns None on remainder failure or overflow.
        #[export_rils]
        pub fn checked_rem(self, other: Self) -> Option<Self> {
            Self::optional(self.0.checked_rem(other.0))
        }
        /// Returns the negated value, or None when it cannot be represented.
        #[export_rils]
        pub fn checked_neg(self) -> Option<Self> {
            Self::optional(self.0.checked_neg())
        }
        /// Returns the absolute value, or None on signed minimum overflow.
        #[export_rils]
        pub fn checked_abs(self) -> Option<Self> {
            Self::optional(IntegerMagnitude::checked_abs(self.0))
        }
        /// Raises to a power, returning None on overflow.
        #[export_rils]
        pub fn checked_pow(self, exponent: u32) -> Option<Self> {
            Self::optional(self.0.checked_pow(exponent))
        }
        /// Shifts left, returning None when the shift is at least the bit width.
        #[export_rils]
        pub fn checked_shl(self, shift: u32) -> Option<Self> {
            Self::optional(self.0.checked_shl(shift))
        }
        /// Shifts right, returning None when the shift is at least the bit width.
        #[export_rils]
        pub fn checked_shr(self, shift: u32) -> Option<Self> {
            Self::optional(self.0.checked_shr(shift))
        }

        /// Adds with two's-complement wrapping.
        #[export_rils]
        pub fn wrapping_add(self, other: Self) -> Self {
            Self(self.0.wrapping_add(other.0))
        }
        /// Subtracts with two's-complement wrapping.
        #[export_rils]
        pub fn wrapping_sub(self, other: Self) -> Self {
            Self(self.0.wrapping_sub(other.0))
        }
        /// Multiplies with two's-complement wrapping.
        #[export_rils]
        pub fn wrapping_mul(self, other: Self) -> Self {
            Self(self.0.wrapping_mul(other.0))
        }
        /// Negates with two's-complement wrapping.
        #[export_rils]
        pub fn wrapping_neg(self) -> Self {
            Self(self.0.wrapping_neg())
        }
        /// Raises to a power with wrapping arithmetic.
        #[export_rils]
        pub fn wrapping_pow(self, exponent: u32) -> Self {
            Self(self.0.wrapping_pow(exponent))
        }
        /// Shifts left after reducing the shift modulo the bit width.
        #[export_rils]
        pub fn wrapping_shl(self, shift: u32) -> Self {
            Self(self.0.wrapping_shl(shift))
        }
        /// Shifts right after reducing the shift modulo the bit width.
        #[export_rils]
        pub fn wrapping_shr(self, shift: u32) -> Self {
            Self(self.0.wrapping_shr(shift))
        }

        /// Adds while saturating at the numeric bounds.
        #[export_rils]
        pub fn saturating_add(self, other: Self) -> Self {
            Self(self.0.saturating_add(other.0))
        }
        /// Subtracts while saturating at the numeric bounds.
        #[export_rils]
        pub fn saturating_sub(self, other: Self) -> Self {
            Self(self.0.saturating_sub(other.0))
        }
        /// Multiplies while saturating at the numeric bounds.
        #[export_rils]
        pub fn saturating_mul(self, other: Self) -> Self {
            Self(self.0.saturating_mul(other.0))
        }
        /// Negates while saturating at the numeric bounds.
        #[export_rils]
        pub fn saturating_neg(self) -> Self {
            Self(IntegerMagnitude::saturating_neg(self.0))
        }
        /// Returns the absolute value, saturating signed minimum at MAX.
        #[export_rils]
        pub fn saturating_abs(self) -> Self {
            Self(IntegerMagnitude::saturating_abs(self.0))
        }
        /// Raises to a power while saturating at the numeric bounds.
        #[export_rils]
        pub fn saturating_pow(self, exponent: u32) -> Self {
            let mut result: TNum = 1;
            let mut base = self.0;
            let mut power = exponent;
            while power > 0 {
                if power & 1 == 1 {
                    result = result.saturating_mul(base);
                }
                power >>= 1;
                if power > 0 {
                    base = base.saturating_mul(base);
                }
            }
            Self(result)
        }

        /// Returns the wrapped sum and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_add(self, other: Self) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_add(other.0))
        }
        /// Returns the wrapped difference and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_sub(self, other: Self) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_sub(other.0))
        }
        /// Returns the wrapped product and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_mul(self, other: Self) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_mul(other.0))
        }
        /// Returns the wrapped negation and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_neg(self) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_neg())
        }
        /// Returns the wrapped absolute value and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_abs(self) -> (Self, bool) {
            Self::overflowed(IntegerMagnitude::overflowing_abs(self.0))
        }
        /// Returns the wrapped power and whether overflow occurred.
        #[export_rils]
        pub fn overflowing_pow(self, exponent: u32) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_pow(exponent))
        }
        /// Returns the wrapped left shift and whether the shift exceeded the bit width.
        #[export_rils]
        pub fn overflowing_shl(self, shift: u32) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_shl(shift))
        }
        /// Returns the wrapped right shift and whether the shift exceeded the bit width.
        #[export_rils]
        pub fn overflowing_shr(self, shift: u32) -> (Self, bool) {
            Self::overflowed(self.0.overflowing_shr(shift))
        }

        /// Returns the number of one bits.
        #[export_rils]
        pub fn count_ones(self) -> u32 {
            self.0.count_ones()
        }
        /// Returns the number of zero bits.
        #[export_rils]
        pub fn count_zeros(self) -> u32 {
            self.0.count_zeros()
        }
        /// Returns the number of leading zero bits.
        #[export_rils]
        pub fn leading_zeros(self) -> u32 {
            self.0.leading_zeros()
        }
        /// Returns the number of trailing zero bits.
        #[export_rils]
        pub fn trailing_zeros(self) -> u32 {
            self.0.trailing_zeros()
        }
        /// Rotates bits to the left.
        #[export_rils]
        pub fn rotate_left(self, shift: u32) -> Self {
            Self(self.0.rotate_left(shift))
        }
        /// Rotates bits to the right.
        #[export_rils]
        pub fn rotate_right(self, shift: u32) -> Self {
            Self(self.0.rotate_right(shift))
        }
        /// Raises to a non-negative integer power, failing on overflow.
        #[export_rils]
        pub fn pow(self, exponent: u32) -> Self {
            match self.0.checked_pow(exponent) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
        /// Computes Euclidean division, failing on zero or overflow.
        #[export_rils]
        pub fn div_euclid(self, other: Self) -> Self {
            if other.0 == 0 {
                panic!("division by zero");
            }
            match self.0.checked_div_euclid(other.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
        /// Computes the least non-negative remainder, failing on zero or overflow.
        #[export_rils]
        pub fn rem_euclid(self, other: Self) -> Self {
            if other.0 == 0 {
                panic!("division by zero");
            }
            match self.0.checked_rem_euclid(other.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
        /// Returns the absolute value, failing on signed minimum overflow.
        #[export_rils]
        pub fn abs(self) -> Self {
            match IntegerMagnitude::checked_abs(self.0) {
                Some(value) => Self(value),
                None => panic!("integer overflow"),
            }
        }
        /// Reverses the byte order.
        #[export_rils]
        pub fn swap_bytes(self) -> Self {
            Self(self.0.swap_bytes())
        }
        /// Reverses the order of bits.
        #[export_rils]
        pub fn reverse_bits(self) -> Self {
            Self(self.0.reverse_bits())
        }

        /// The smallest value representable by this integer type.
        #[constant]
        #[export_rils]
        pub fn MIN() -> Self {
            Self(TNum::MIN)
        }
        /// The largest value representable by this integer type.
        #[constant]
        #[export_rils]
        pub fn MAX() -> Self {
            Self(TNum::MAX)
        }
        /// The width of this integer type in bits.
        #[constant]
        #[export_rils]
        pub fn BITS() -> u32 {
            TNum::BITS
        }
    }
}

pub use native::Number;
