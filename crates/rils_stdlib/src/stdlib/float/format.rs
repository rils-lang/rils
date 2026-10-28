//! Formatting policy shared by every declared floating-point primitive.

use std::fmt;

use rils_native::LeafFormatPolicy;
use rils_syntax::format::{FormatKind, FormatSpec};

pub struct NativeFormat;

impl<T> LeafFormatPolicy<T> for NativeFormat
where
    T: fmt::Display + fmt::LowerExp + fmt::UpperExp + Default + PartialOrd,
{
    fn format(
        value: &T,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        Ok(match spec.kind {
            FormatKind::Display => (|| {
                // Keep the language's existing nonnegative comparison, including -0.
                if spec.sign_plus && value >= &T::default() {
                    formatter.write_str("+")?;
                }
                match spec.precision {
                    Some(precision) => write!(formatter, "{value:.precision$}"),
                    None => write!(formatter, "{value}"),
                }
            })(),
            // Rils float Debug has the same spelling as Display.
            FormatKind::Debug => write!(formatter, "{value}"),
            FormatKind::LowerExp => match spec.precision {
                Some(precision) => write!(formatter, "{value:.precision$e}"),
                None => write!(formatter, "{value:e}"),
            },
            FormatKind::UpperExp => match spec.precision {
                Some(precision) => write!(formatter, "{value:.precision$E}"),
                None => write!(formatter, "{value:E}"),
            },
            FormatKind::Binary
            | FormatKind::Octal
            | FormatKind::LowerHex
            | FormatKind::UpperHex => {
                return Err(format!(
                    "integer formatting is not supported for `{}`",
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
        Type::Float(_) | Type::FloatVariable(_) | Type::FloatInference(_)
    ) && matches!(
        kind,
        FormatKind::Display | FormatKind::Debug | FormatKind::LowerExp | FormatKind::UpperExp
    ))
    .then(Vec::new)
}
