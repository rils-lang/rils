//! Native methods for the built-in owned UTF-8 string.

use super::{iterator::Iter, prelude::Option};
use rils_stdlib_macros::decl_rils;

mod format;

/// The exported string methods use the common iterator adapter.
pub type Iterator<T> = Iter<T>;

fn optional<T>(value: std::option::Option<T>) -> Option<T> {
    match value {
        Some(value) => Option::Some(value),
        None => Option::None,
    }
}

#[decl_rils(core::string)]
mod native {
    use super::{Iter, Iterator, Option, optional};

    /// An owned UTF-8 string.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[rils_impl(Clone, Eq, PartialEq, PartialOrd, Ord, Hash)]
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct String(std::string::String);

    #[rils_impl]
    impl Default for String {
        /// Constructs an empty owned string.
        fn default() -> Self {
            Self(std::string::String::default())
        }
    }

    #[rils_impl]
    impl ::core::ops::Add for String {
        type Output = Self;

        /// Appends an owned string, consuming both operands.
        fn add(mut self, rhs: Self) -> Self {
            self.0.push_str(&rhs.0);
            self
        }
    }

    impl String {
        /// Returns the UTF-8 byte length.
        #[export_rils]
        pub fn len(&self) -> usize {
            self.0.len()
        }
        /// Returns true when the string has no bytes.
        #[export_rils]
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
        /// Returns true when the substring is present.
        #[export_rils]
        pub fn contains(&self, pattern: String) -> bool {
            self.0.contains(&pattern.0)
        }
        /// Tests the string prefix.
        #[export_rils]
        pub fn starts_with(&self, prefix: String) -> bool {
            self.0.starts_with(&prefix.0)
        }
        /// Tests the string suffix.
        #[export_rils]
        pub fn ends_with(&self, suffix: String) -> bool {
            self.0.ends_with(&suffix.0)
        }
        /// Returns the byte offset of the first match.
        #[export_rils]
        pub fn find(&self, pattern: String) -> Option<usize> {
            optional(self.0.find(&pattern.0))
        }
        /// Returns a string without leading or trailing whitespace.
        #[export_rils]
        pub fn trim(&self) -> String {
            Self(self.0.trim().to_owned())
        }
        /// Replaces every matching substring.
        #[export_rils]
        pub fn replace(&self, from: String, to: String) -> String {
            Self(self.0.replace(&from.0, &to.0))
        }
        /// Returns a string without leading whitespace.
        #[export_rils]
        pub fn trim_start(&self) -> String {
            Self(self.0.trim_start().to_owned())
        }
        /// Returns a string without trailing whitespace.
        #[export_rils]
        pub fn trim_end(&self) -> String {
            Self(self.0.trim_end().to_owned())
        }
        /// Returns the Unicode lowercase mapping.
        #[export_rils]
        pub fn to_lowercase(&self) -> String {
            Self(self.0.to_lowercase())
        }
        /// Returns the Unicode uppercase mapping.
        #[export_rils]
        pub fn to_uppercase(&self) -> String {
            Self(self.0.to_uppercase())
        }
        /// Repeats the string n times.
        #[export_rils]
        pub fn repeat(&self, count: usize) -> String {
            Self(self.0.repeat(count))
        }
        /// Returns the byte offset of the final match.
        #[export_rils]
        pub fn rfind(&self, pattern: String) -> Option<usize> {
            optional(self.0.rfind(&pattern.0))
        }
        /// Removes one matching prefix.
        #[export_rils]
        pub fn strip_prefix(&self, prefix: String) -> Option<String> {
            optional(
                self.0
                    .strip_prefix(&prefix.0)
                    .map(|value| Self(value.to_owned())),
            )
        }
        /// Removes one matching suffix.
        #[export_rils]
        pub fn strip_suffix(&self, suffix: String) -> Option<String> {
            optional(
                self.0
                    .strip_suffix(&suffix.0)
                    .map(|value| Self(value.to_owned())),
            )
        }
        /// Iterates over Unicode scalar values.
        #[export_rils]
        pub fn chars(&self) -> Iterator<char> {
            let source = self.0.clone();
            let mut offset = 0;
            Iter::from_generator(std::iter::from_fn(move || {
                let value = source.get(offset..)?.chars().next()?;
                offset += value.len_utf8();
                Some(value)
            }))
        }
        /// Iterates over UTF-8 bytes.
        #[export_rils]
        pub fn bytes(&self) -> Iterator<u8> {
            let source = self.0.clone();
            let mut offset = 0;
            Iter::from_generator(std::iter::from_fn(move || {
                let value = source.as_bytes().get(offset).copied()?;
                offset += 1;
                Some(value)
            }))
        }
        /// Iterates over lines without their terminators.
        #[export_rils]
        pub fn lines(&self) -> Iterator<String> {
            let source = self.0.clone();
            let mut offset = 0;
            Iter::from_generator(std::iter::from_fn(move || {
                let rest = source.get(offset..)?;
                if rest.is_empty() {
                    return None;
                }
                let end = rest.find('\n').unwrap_or(rest.len());
                let line = &rest[..end];
                offset += end + usize::from(end < rest.len());
                Some(Self(line.strip_suffix('\r').unwrap_or(line).to_owned()))
            }))
        }
        /// Iterates over substrings separated by the pattern.
        #[export_rils]
        pub fn split(&self, pattern: String) -> Iterator<String> {
            let source = self.0.clone();
            let pattern = pattern.0;
            let mut offset = 0;
            let mut started = false;
            let mut finished = false;
            Iter::from_generator(std::iter::from_fn(move || {
                if finished {
                    return None;
                }
                if pattern.is_empty() {
                    if !started {
                        started = true;
                        return Some(Self(std::string::String::new()));
                    }
                    if let Some(value) = source[offset..].chars().next() {
                        offset += value.len_utf8();
                        return Some(Self(value.to_string()));
                    }
                    finished = true;
                    return Some(Self(std::string::String::new()));
                }
                let rest = &source[offset..];
                if let Some(end) = rest.find(&pattern) {
                    offset += end + pattern.len();
                    Some(Self(rest[..end].to_owned()))
                } else {
                    finished = true;
                    Some(Self(rest.to_owned()))
                }
            }))
        }
    }

    impl From<std::string::String> for String {
        fn from(value: std::string::String) -> Self {
            Self(value)
        }
    }

    impl From<String> for std::string::String {
        fn from(value: String) -> Self {
            value.0
        }
    }

    impl AsRef<std::string::String> for String {
        fn as_ref(&self) -> &std::string::String {
            &self.0
        }
    }
}

pub use native::String;

impl crate::host_value::RilsHostType for String {
    type Native = Self;
    fn from_native(value: Self) -> Self {
        value
    }
    fn as_native_ref(value: &Self) -> &Self {
        value
    }
}

impl crate::native::bridge::NativeOutput for String {
    fn output_type() -> crate::Type {
        crate::Type::String
    }
    fn prepare(
        context: &impl crate::native::bridge::OutputContext,
    ) -> Result<crate::native::bridge::OutputPlan<Self>, std::string::String> {
        Ok(crate::native::bridge::OutputPlan::new(
            context.layout(&Self::output_type())?,
            |value, layout| rils_value::DynamicValue::from_rust(layout, value),
        ))
    }
}

impl crate::native::bridge::NativeOutput for std::string::String {
    fn output_type() -> crate::Type {
        crate::Type::String
    }
    fn prepare(
        context: &impl crate::native::bridge::OutputContext,
    ) -> Result<crate::native::bridge::OutputPlan<Self>, Self> {
        let native = context.plan::<String>()?;
        Ok(crate::native::bridge::OutputPlan::new(
            native.layout()?,
            move |value, _| native.encode(String::from(value)),
        ))
    }
}

impl std::fmt::Debug for String {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_ref(), formatter)
    }
}

pub const NATIVE_EQUALITY_STRING: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<String>();

fn native_element_matches(ty: &rils_syntax::Type) -> bool {
    ty == &rils_syntax::Type::String
}

fn clone_borrowed_element(
    item: rils_value::DynamicValueRef<'_>,
) -> Result<rils_value::DynamicValue, std::string::String> {
    let text = item.with_rust::<String, _>(Clone::clone)?;
    rils_value::DynamicValue::from_rust(item.layout()?, text)
}

pub const NATIVE_ELEMENT_STRING: rils_native::ElementRegistration =
    rils_native::ElementRegistration {
        matches: native_element_matches,
        clone_borrowed: clone_borrowed_element,
    };

pub const NATIVE_FORMAT_STRING: rils_native::FormatRegistration =
    rils_native::FormatRegistration::projected::<String, std::string::String, format::NativeFormat>(
    ).with_type(native_element_matches).with_capability(|ty, kind| (ty == &rils_syntax::Type::String && matches!(kind, rils_syntax::format::FormatKind::Display | rils_syntax::format::FormatKind::Debug)).then(std::vec::Vec::new));
pub const NATIVE_COMPARISON_STRING: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<String>();

impl crate::native::bridge::NativeInput for String {
    fn input_type() -> crate::Type {
        crate::Type::String
    }
    fn decode(value: rils_value::DynamicValue) -> Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        value.into_rust::<Self>().map_err(|failure| failure.1)
    }
}

impl crate::native::bridge::NativeInput for std::string::String {
    fn input_type() -> crate::Type {
        crate::Type::String
    }
    fn decode(value: rils_value::DynamicValue) -> Result<Self, std::string::String> {
        crate::native::bridge::check_input::<Self>(&value)?;
        <String as crate::native::bridge::NativeInput>::decode(value).map(Into::into)
    }
}
