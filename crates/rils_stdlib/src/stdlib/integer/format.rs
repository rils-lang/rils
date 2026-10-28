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
            FormatKind::Binary => match (spec.sign_plus, spec.alternate) {
                (true, true) => write!(formatter, "{value:+#b}"),
                (true, false) => write!(formatter, "{value:+b}"),
                (false, true) => write!(formatter, "{value:#b}"),
                (false, false) => write!(formatter, "{value:b}"),
            },
            FormatKind::Octal => match (spec.sign_plus, spec.alternate) {
                (true, true) => write!(formatter, "{value:+#o}"),
                (true, false) => write!(formatter, "{value:+o}"),
                (false, true) => write!(formatter, "{value:#o}"),
                (false, false) => write!(formatter, "{value:o}"),
            },
            FormatKind::LowerHex => match (spec.sign_plus, spec.alternate) {
                (true, true) => write!(formatter, "{value:+#x}"),
                (true, false) => write!(formatter, "{value:+x}"),
                (false, true) => write!(formatter, "{value:#x}"),
                (false, false) => write!(formatter, "{value:x}"),
            },
            FormatKind::UpperHex => match (spec.sign_plus, spec.alternate) {
                (true, true) => write!(formatter, "{value:+#X}"),
                (true, false) => write!(formatter, "{value:+X}"),
                (false, true) => write!(formatter, "{value:#X}"),
                (false, false) => write!(formatter, "{value:X}"),
            },
            FormatKind::LowerExp | FormatKind::UpperExp => {
                return Err(format!(
                    "exponential formatting is not supported for `{}`",
                    std::any::type_name::<T>()
                ));
            }
        })
    }
}

pub fn requirements(ty: &rils_syntax::Type, kind: FormatKind) -> Option<Vec<rils_syntax::Type>> {
    use rils_syntax::Type;
    (matches!(
        ty,
        Type::Integer(_) | Type::IntegerVariable(_) | Type::IntegerInference(_)
    ) && matches!(
        kind,
        FormatKind::Display
            | FormatKind::Debug
            | FormatKind::Binary
            | FormatKind::Octal
            | FormatKind::LowerHex
            | FormatKind::UpperHex
    ))
    .then(Vec::new)
}
