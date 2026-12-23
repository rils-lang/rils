//! Native methods for the built-in floating-point types.

use rils_stdlib_macros::decl_rils;

use super::num::{ParseFloatError, parse_float};

mod format;
pub use format::{NativeFormat, requirements as format_requirements};

#[decl_rils(core::float)]
mod native {
    use super::{ParseFloatError, parse_float};
    #[rils_impl(Clone, Copy, PartialEq, PartialOrd)]
    primitive_float_family!(f32, f64);

    #[rils_impl]
    impl<TNum> ::core::ops::Add for Number<TNum> {
        type Output = Self;
        /// Adds two floating-point values.
        fn add(self, rhs: Self) -> Self {
            Self(self.0 + rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Sub for Number<TNum> {
        type Output = Self;
        /// Subtracts two floating-point values.
        fn sub(self, rhs: Self) -> Self {
            Self(self.0 - rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Mul for Number<TNum> {
        type Output = Self;
        /// Multiplies two floating-point values.
        fn mul(self, rhs: Self) -> Self {
            Self(self.0 * rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Div for Number<TNum> {
        type Output = Self;
        /// Divides two floating-point values, rejecting zero divisors.
        fn div(self, rhs: Self) -> Self {
            if rhs.0 == 0.0 {
                panic!("division by zero");
            }
            Self(self.0 / rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Rem for Number<TNum> {
        type Output = Self;
        /// Returns the floating-point remainder, rejecting zero divisors.
        fn rem(self, rhs: Self) -> Self {
            if rhs.0 == 0.0 {
                panic!("division by zero");
            }
            Self(self.0 % rhs.0)
        }
    }

    #[rils_impl]
    impl<TNum> ::core::ops::Neg for Number<TNum> {
        type Output = Self;
        /// Reverses the sign, including signed zero and NaN.
        fn neg(self) -> Self {
            Self(-self.0)
        }
    }

    impl<TNum> rils_stdlib::arithmetic::PrimitiveArithmetic for Number<TNum> {
        fn binary(
            self,
            operator: rils_syntax::ast::BinaryOp,
            right: Self,
        ) -> std::result::Result<rils_stdlib::arithmetic::ArithmeticResult<Self>, std::string::String>
        {
            use rils_stdlib::arithmetic::ArithmeticResult;
            use rils_syntax::ast::BinaryOp::*;
            Ok(match operator {
                Add => ArithmeticResult::Number(<Self as ::core::ops::Add>::add(self, right)),
                Subtract => ArithmeticResult::Number(<Self as ::core::ops::Sub>::sub(self, right)),
                Multiply => ArithmeticResult::Number(<Self as ::core::ops::Mul>::mul(self, right)),
                Divide => ArithmeticResult::Number(self.__rils_try_Div_div(right)?),
                Remainder => ArithmeticResult::Number(self.__rils_try_Rem_rem(right)?),
                BitAnd | BitOr | BitXor | ShiftLeft | ShiftRight => {
                    return Err(
                        "bitwise operators are not supported on floating-point values".into(),
                    );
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
        /// Returns positive zero with this floating-point type's precision.
        fn default() -> Self {
            Self(TNum::default())
        }
    }

    #[rils_impl]
    impl<TNum> ::core::str::FromStr for Number<TNum> {
        type Err = ParseFloatError;

        /// Parses a floating-point number from a string slice.
        fn from_str(s: &str) -> std::result::Result<Self, ParseFloatError> {
            parse_float::<TNum>(s).map(Self)
        }
    }

    #[allow(non_snake_case)]
    impl<TNum> Number<TNum> {
        /// Returns whether the value is NaN.
        #[export_rils]
        pub fn is_nan(self) -> bool {
            self.0.is_nan()
        }
        /// Returns whether the value is positive or negative infinity.
        #[export_rils]
        pub fn is_infinite(self) -> bool {
            self.0.is_infinite()
        }
        /// Returns whether the value is neither infinite nor NaN.
        #[export_rils]
        pub fn is_finite(self) -> bool {
            self.0.is_finite()
        }
        /// Returns whether the value is neither zero, subnormal, infinite nor NaN.
        #[export_rils]
        pub fn is_normal(self) -> bool {
            self.0.is_normal()
        }
        /// Returns whether the sign is positive, including positive zero and positive NaN.
        #[export_rils]
        pub fn is_sign_positive(self) -> bool {
            self.0.is_sign_positive()
        }
        /// Returns whether the sign is negative, including negative zero and negative NaN.
        #[export_rils]
        pub fn is_sign_negative(self) -> bool {
            self.0.is_sign_negative()
        }
        /// Returns the absolute value.
        #[export_rils]
        pub fn abs(self) -> Self {
            Self(self.0.abs())
        }
        /// Returns 1 or -1 according to the sign, preserving NaN.
        #[export_rils]
        pub fn signum(self) -> Self {
            Self(self.0.signum())
        }
        /// Returns the magnitude of self with the sign of the argument.
        #[export_rils]
        pub fn copysign(self, sign: Self) -> Self {
            Self(self.0.copysign(sign.0))
        }
        /// Returns the greatest integer less than or equal to the value.
        #[export_rils]
        pub fn floor(self) -> Self {
            Self(self.0.floor())
        }
        /// Returns the smallest integer greater than or equal to the value.
        #[export_rils]
        pub fn ceil(self) -> Self {
            Self(self.0.ceil())
        }
        /// Rounds to the nearest integer, with halfway cases away from zero.
        #[export_rils]
        pub fn round(self) -> Self {
            Self(self.0.round())
        }
        /// Returns the integer part of the value.
        #[export_rils]
        pub fn trunc(self) -> Self {
            Self(self.0.trunc())
        }
        /// Returns the fractional part of the value.
        #[export_rils]
        pub fn fract(self) -> Self {
            Self(self.0.fract())
        }
        /// Returns the square root, or NaN for a negative value.
        #[export_rils]
        pub fn sqrt(self) -> Self {
            Self(self.0.sqrt())
        }
        /// Returns the reciprocal.
        #[export_rils]
        pub fn recip(self) -> Self {
            Self(self.0.recip())
        }
        /// Returns the natural logarithm of the value.
        #[export_rils]
        pub fn ln(self) -> Self {
            Self(self.0.ln())
        }
        /// Returns the base 2 logarithm of the value.
        #[export_rils]
        pub fn log2(self) -> Self {
            Self(self.0.log2())
        }
        /// Returns the base 10 logarithm of the value.
        #[export_rils]
        pub fn log10(self) -> Self {
            Self(self.0.log10())
        }
        /// Returns `e^(self)`, the exponential function.
        #[export_rils]
        pub fn exp(self) -> Self {
            Self(self.0.exp())
        }
        /// Returns `2^(self)`.
        #[export_rils]
        pub fn exp2(self) -> Self {
            Self(self.0.exp2())
        }
        /// Raises the value to a floating-point power.
        #[export_rils]
        pub fn powf(self, n: Self) -> Self {
            Self(self.0.powf(n.0))
        }
        /// Raises the value to an integer power.
        #[export_rils]
        pub fn powi(self, n: i32) -> Self {
            Self(self.0.powi(n))
        }
        /// Returns the minimum, ignoring NaN when exactly one operand is NaN.
        #[export_rils]
        pub fn min(self, other: Self) -> Self {
            Self(self.0.min(other.0))
        }
        /// Returns the maximum, ignoring NaN when exactly one operand is NaN.
        #[export_rils]
        pub fn max(self, other: Self) -> Self {
            Self(self.0.max(other.0))
        }
        /// Restricts the value to the inclusive interval, failing for invalid bounds.
        #[export_rils]
        pub fn clamp(self, minimum: Self, maximum: Self) -> Self {
            if minimum.0.is_nan() || maximum.0.is_nan() || minimum.0 > maximum.0 {
                panic!("float clamp requires non-NaN bounds with min <= max");
            }
            Self(self.0.clamp(minimum.0, maximum.0))
        }
        /// Computes self * a + b with one rounding operation.
        #[export_rils]
        pub fn mul_add(self, multiplier: Self, addend: Self) -> Self {
            Self(self.0.mul_add(multiplier.0, addend.0))
        }
        /// Converts to f32, allowing IEEE-754 precision rounding.
        #[export_rils]
        #[allow(clippy::unnecessary_cast)]
        pub fn to_f32(self) -> f32 {
            self.0 as f32
        }
        /// Converts to f64 without precision loss.
        #[export_rils]
        #[allow(clippy::unnecessary_cast)]
        pub fn to_f64(self) -> f64 {
            self.0 as f64
        }

        /// The smallest finite value.
        #[export_rils]
        #[constant]
        pub fn MIN() -> Self {
            Self(TNum::MIN)
        }
        /// The largest finite value.
        #[export_rils]
        #[constant]
        pub fn MAX() -> Self {
            Self(TNum::MAX)
        }
        /// The difference between 1 and the next representable value.
        #[export_rils]
        #[constant]
        pub fn EPSILON() -> Self {
            Self(TNum::EPSILON)
        }
        /// The smallest positive normal value.
        #[export_rils]
        #[constant]
        pub fn MIN_POSITIVE() -> Self {
            Self(TNum::MIN_POSITIVE)
        }
        /// A not-a-number value.
        #[export_rils]
        #[constant]
        pub fn NAN() -> Self {
            Self(TNum::NAN)
        }
        /// Positive infinity.
        #[export_rils]
        #[constant]
        pub fn INFINITY() -> Self {
            Self(TNum::INFINITY)
        }
        /// Negative infinity.
        #[export_rils]
        #[constant]
        pub fn NEG_INFINITY() -> Self {
            Self(TNum::NEG_INFINITY)
        }
    }

    #[rils_instances(f32)]
    impl<TNum> Number<TNum> {
        /// Returns the raw IEEE-754 bit pattern of this f32.
        #[export_rils]
        pub fn to_bits(self) -> u32 {
            self.0.to_bits()
        }

        /// Creates an f32 from its raw IEEE-754 bit pattern.
        #[export_rils]
        pub fn from_bits(bits: u32) -> Self {
            Self(TNum::from_bits(bits))
        }
    }

    #[rils_instances(f64)]
    impl<TNum> Number<TNum> {
        /// Returns the raw IEEE-754 bit pattern of this f64.
        #[export_rils]
        pub fn to_bits(self) -> u64 {
            self.0.to_bits()
        }

        /// Creates an f64 from its raw IEEE-754 bit pattern.
        #[export_rils]
        pub fn from_bits(bits: u64) -> Self {
            Self(TNum::from_bits(bits))
        }
    }
}

pub use native::Number;
