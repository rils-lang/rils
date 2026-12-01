//! Borrowed formatting of UTF-8 text with character-based precision.

use std::fmt;

use rils_native::LeafFormatPolicy;
use rils_syntax::format::{FormatKind, FormatSpec};

pub struct NativeFormat;

impl LeafFormatPolicy<String> for NativeFormat {
    fn format(
        value: &String,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        Ok(match spec.kind {
            FormatKind::Display => {
                let end = spec
                    .precision
                    .and_then(|precision| value.char_indices().nth(precision))
                    .map_or(value.len(), |(index, _)| index);
                formatter.write_str(&value[..end])
            }
            FormatKind::Debug if spec.alternate => write!(formatter, "{value:#?}"),
            FormatKind::Debug => write!(formatter, "{value:?}"),
            FormatKind::Binary
            | FormatKind::Octal
            | FormatKind::LowerHex
            | FormatKind::UpperHex => {
                return Err("integer formatting is not supported for `string`".into());
            }
            FormatKind::LowerExp | FormatKind::UpperExp => {
                return Err("exponential formatting is not supported for `string`".into());
            }
        })
    }
}
