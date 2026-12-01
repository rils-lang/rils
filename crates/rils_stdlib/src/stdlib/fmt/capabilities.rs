//! Static formatting contracts queried through the same native registry.
use rils_syntax::{Type, format::FormatKind};

pub fn requirements(ty: &Type, kind: FormatKind) -> Option<Vec<Type>> {
    crate::native::registry().format_requirements(ty, kind)
}

pub fn trait_name(kind: FormatKind) -> Option<&'static str> {
    match kind {
        FormatKind::Display => Some("Display"),
        FormatKind::Debug => Some("Debug"),
        _ => None,
    }
}

pub fn diagnostic(kind: FormatKind, ty: &Type) -> String {
    match kind {
        FormatKind::Display | FormatKind::Debug => format!(
            "type `{ty}` does not implement `{}`",
            trait_name(kind).unwrap()
        ),
        FormatKind::Binary | FormatKind::Octal | FormatKind::LowerHex | FormatKind::UpperHex => {
            format!("format type `{kind:?}` requires an integer, found `{ty}`")
        }
        FormatKind::LowerExp | FormatKind::UpperExp => {
            format!("format type `{kind:?}` requires a float, found `{ty}`")
        }
    }
}
