//! Native methods for the built-in owned UTF-8 string.

use rils_stdlib_macros::decl_rils;

use super::prelude::Option;

pub mod context;
pub mod format;

#[decl_rils(core::string)]
mod native {
    use super::Option;
    /// An owned, growable UTF-8 string.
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
    impl ::core::ops::Add<&str> for String {
        type Output = Self;

        /// Appends a string slice onto this owned string.
        #[rils_context(rils_stdlib::stdlib::string::context::add)]
        fn add(mut self, rhs: &str) -> Self {
            self.0.push_str(rhs);
            self
        }
    }

    #[rils_impl]
    impl ::core::ops::Deref for String {
        type Target = str;

        /// Dereferences this owned string into a `&str` slice.
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::string::context::as_str)]
        fn deref(&self) -> &str {
            self.0.as_str()
        }
    }

    impl String {
        /// Creates a new empty owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::new)]
        pub fn new() -> String {
            Self(std::string::String::new())
        }

        /// Creates a new empty owned string with at least the specified byte capacity.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::with_capacity)]
        pub fn with_capacity(capacity: usize) -> String {
            Self(std::string::String::with_capacity(capacity))
        }

        /// Copies a string slice into a new owned string.
        pub fn from(value: &str) -> String {
            Self(value.to_owned())
        }

        /// Converts a vector of bytes to an owned UTF-8 `string`, returning a `std::io::Error`
        /// with `ErrorKind::InvalidData` if the bytes are not valid UTF-8.
        #[export_rils]
        #[rils_return(Result<String, std::io::Error>)]
        #[rils_context(rils_stdlib::stdlib::string::context::from_utf8)]
        pub fn from_utf8(bytes: Vec<u8>) -> super::super::prelude::Result<String, std::io::Error> {
            match std::string::String::from_utf8(bytes) {
                Ok(text) => super::super::prelude::Result::Ok(Self(text)),
                Err(error) => super::super::prelude::Result::Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    error.to_string(),
                )),
            }
        }

        /// Converts a slice of bytes to an owned `string`, replacing invalid UTF-8 sequences
        /// with the Unicode replacement character (`U+FFFD`).
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::from_utf8_lossy)]
        pub fn from_utf8_lossy(bytes: &[u8]) -> String {
            Self(std::string::String::from_utf8_lossy(bytes).into_owned())
        }

        /// Borrows the entire owned string as a `&str` slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::string::context::as_str)]
        pub fn as_str(&self) -> &str {
            self.0.as_str()
        }

        /// Returns the byte capacity currently allocated for this string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::capacity)]
        pub fn capacity(&self) -> usize {
            self.0.capacity()
        }

        /// Reserves capacity for at least `additional` more bytes to be inserted.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::reserve)]
        pub fn reserve(&mut self, additional: usize) {
            self.0.reserve(additional);
        }

        /// Shrinks the capacity of this string as much as possible.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::shrink_to_fit)]
        pub fn shrink_to_fit(&mut self) {
            self.0.shrink_to_fit();
        }

        /// Appends a single Unicode scalar value to the end of this string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::push)]
        pub fn push(&mut self, ch: char) {
            self.0.push(ch);
        }

        /// Appends a string slice to the end of this string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::push_str)]
        pub fn push_str(&mut self, value: &str) {
            self.0.push_str(value);
        }

        /// Removes the last Unicode scalar value from this string and returns it, or `None` if empty.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::pop)]
        pub fn pop(&mut self) -> Option<char> {
            match self.0.pop() {
                Some(ch) => Option::Some(ch),
                None => Option::None,
            }
        }

        /// Shortens this string to `new_len` bytes, failing if `new_len` is not on a UTF-8 char boundary.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::truncate)]
        pub fn truncate(&mut self, new_len: usize) {
            self.0.truncate(new_len);
        }

        /// Inserts a single `char` at UTF-8 byte offset `idx`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::insert)]
        pub fn insert(&mut self, idx: usize, ch: char) {
            self.0.insert(idx, ch);
        }

        /// Inserts a string slice at UTF-8 byte offset `idx`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::insert_str)]
        pub fn insert_str(&mut self, idx: usize, value: &str) {
            self.0.insert_str(idx, value);
        }

        /// Removes and returns the `char` at UTF-8 byte offset `idx`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::remove)]
        pub fn remove(&mut self, idx: usize) -> char {
            self.0.remove(idx)
        }

        /// Splits this string into two at UTF-8 byte offset `at`, returning `[at..len]`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::split_off)]
        pub fn split_off(&mut self, at: usize) -> String {
            Self(self.0.split_off(at))
        }

        /// Truncates this string, removing all contents.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::string::context::clear)]
        pub fn clear(&mut self) {
            self.0.clear();
        }
    }

    #[rils_source_impl]
    impl string {
        /// Retains only the characters specified by `predicate`, preserving order.
        fn retain<F: core::ops::FnMut<(char,), bool>>(&mut self, predicate: F) {
            let mut kept = string::with_capacity(self.len());
            for ch in self.chars() {
                if predicate(ch) {
                    kept.push(ch);
                }
            }
            *self = kept;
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
            move |value, _| native.encode(<String as From<std::string::String>>::from(value)),
        ))
    }
}

impl std::fmt::Debug for String {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_ref() as &std::string::String, formatter)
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
    )
    .with_type(native_element_matches)
    .with_capability(|ty, kind| {
        (matches!(ty, rils_syntax::Type::String | rils_syntax::Type::Str)
            && matches!(
                kind,
                rils_syntax::format::FormatKind::Display | rils_syntax::format::FormatKind::Debug
            ))
        .then(std::vec::Vec::new)
    });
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
