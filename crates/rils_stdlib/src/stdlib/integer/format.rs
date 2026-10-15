//! Formatting policy shared by every declared integer primitive.

use std::fmt;

use rils_native::LeafFormatPolicy;
use rils_syntax::format::{FormatKind, FormatSpec};

pub struct NativeFormat;

impl<T> LeafFormatPolicy<T> for NativeFormat
where
    T: fmt::Display
        + fmt::Debug
        + fmt::Binary
        + fmt::Octal
        + fmt::LowerHex
        + fmt::UpperHex
        + Default
        + PartialOrd,
{
    fn format(
        value: &T,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        Ok(match spec.kind {
            FormatKind::Display => {
                if spec.precision.is_some() {
                    return Err(format!(
                        "format precision is not supported for `{}`",
                        std::any::type_name::<T>()
                    ));
                }
                if spec.sign_plus && value >= &T::default() {
                    write!(formatter, "+{value}")
                } else {
                    write!(formatter, "{value}")
                }
            }
            FormatKind::Debug if spec.alternate => write!(formatter, "{value:#?}"),
            FormatKind::Debug => write!(formatter, "{value:?}"),
            FormatKind::Binary if spec.alternate => write!(formatter, "{value:#b}"),
            FormatKind::Binary => write!(formatter, "{value:b}"),
            FormatKind::Octal if spec.alternate => write!(formatter, "{value:#o}"),
            FormatKind::Octal => write!(formatter, "{value:o}"),
            FormatKind::LowerHex if spec.alternate => write!(formatter, "{value:#x}"),
            FormatKind::LowerHex => write!(formatter, "{value:x}"),
            FormatKind::UpperHex if spec.alternate => write!(formatter, "{value:#X}"),
            FormatKind::UpperHex => write!(formatter, "{value:X}"),
            FormatKind::LowerExp | FormatKind::UpperExp => {
                return Err(format!(
                    "exponential formatting is not supported for `{}`",
                    std::any::type_name::<T>()
                ));
            }
        })
    }
}
