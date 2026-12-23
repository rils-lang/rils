//! `core::str::FromStr`, structured parsing errors, `str::parse`, and standard implementations.

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

#[decl_rils(core::str)]
mod parse_bool_error {
    /// An error returned when parsing a boolean from a string slice fails.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ParseBoolError {
        /// The input string was neither `"true"` nor `"false"`.
        Invalid,
    }
}

#[decl_rils(core::str)]
mod parse_char_error {
    /// An error returned when parsing a single `char` from a string slice fails.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ParseCharError {
        /// The input string was empty.
        EmptyString,
        /// The input string contained more than one Unicode scalar value.
        TooManyChars,
    }
}

#[decl_rils(core::str)]
mod from_str {
    /// Parses a value from a string slice.
    #[rils_trait]
    pub trait FromStr: ::core::str::FromStr {
        /// The error returned when parsing fails.
        type Err;

        /// Parses a string slice to return a value of this type.
        fn from_str(s: &str) -> core::result::Result<Self, <Self as FromStr>::Err>;
    }

    #[rils_source_impl]
    impl str {
        /// Parses this string slice into another type implementing `core::str::FromStr`.
        fn parse<F: core::str::FromStr>(
            &self,
        ) -> core::result::Result<F, <F as core::str::FromStr>::Err> {
            <F as core::str::FromStr>::from_str(self)
        }
    }

    /// Parses `"true"` or `"false"` into a `bool`.
    #[rils_source_impl]
    impl core::str::FromStr for bool {
        type Err = core::str::ParseBoolError;

        fn from_str(s: &str) -> core::result::Result<bool, core::str::ParseBoolError> {
            if s == "true" {
                core::result::Result::Ok(true)
            } else if s == "false" {
                core::result::Result::Ok(false)
            } else {
                core::result::Result::Err(core::str::ParseBoolError::Invalid)
            }
        }
    }

    /// Parses a string slice containing exactly one Unicode scalar value into a `char`.
    #[rils_source_impl]
    impl core::str::FromStr for char {
        type Err = core::str::ParseCharError;

        fn from_str(s: &str) -> core::result::Result<char, core::str::ParseCharError> {
            let mut chars = s.chars();
            match chars.next() {
                core::option::Option::None => {
                    core::result::Result::Err(core::str::ParseCharError::EmptyString)
                }
                core::option::Option::Some(ch) => match chars.next() {
                    core::option::Option::None => core::result::Result::Ok(ch),
                    core::option::Option::Some(_) => {
                        core::result::Result::Err(core::str::ParseCharError::TooManyChars)
                    }
                },
            }
        }
    }

    /// Infallibly copies a string slice into an owned `string`.
    #[rils_source_impl]
    impl core::str::FromStr for string {
        type Err = ();

        fn from_str(s: &str) -> core::result::Result<string, ()> {
            core::result::Result::Ok(s.to_string())
        }
    }
}

pub use from_str::FromStr;
pub use parse_bool_error::ParseBoolError;
pub use parse_char_error::ParseCharError;

fn is_named(ty: &Type, short: &str, qualified: &str) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == short || name == qualified)
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_named(ty, "ParseBoolError", "core::str::ParseBoolError")
        || is_named(ty, "ParseCharError", "core::str::ParseCharError")
}

fn format_parse_bool_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for ParseBoolError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for ParseBoolError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "Invalid",
        (FormatKind::Display, 0) => "provided string was not `true` or `false`",
        _ => return Err("invalid ParseBoolError variant".into()),
    };
    Ok(formatter.write_str(text))
}

fn format_parse_char_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for ParseCharError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for ParseCharError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "EmptyString",
        (FormatKind::Debug, 1) => "TooManyChars",
        (FormatKind::Display, 0) => "cannot parse char from empty string",
        (FormatKind::Display, 1) => "too many characters in string",
        _ => return Err("invalid ParseCharError variant".into()),
    };
    Ok(formatter.write_str(text))
}

pub const NATIVE_FORMAT_PARSE_BOOL_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "ParseBoolError",
                "core::str::ParseBoolError",
            )
        },
        format_parse_bool_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "ParseBoolError", "core::str::ParseBoolError"))
        .then(Vec::new)
    });

pub const NATIVE_FORMAT_PARSE_CHAR_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| {
            is_named(
                layout.rils_type(),
                "ParseCharError",
                "core::str::ParseCharError",
            )
        },
        format_parse_char_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug)
            && is_named(ty, "ParseCharError", "core::str::ParseCharError"))
        .then(Vec::new)
    });
