//! Native methods for the built-in unsized UTF-8 string slice `str`.

use rils_stdlib_macros::decl_rils;

use super::{iterator::Iter, prelude::Option, range::Range, string::String};

pub mod context;
pub mod parse;

/// Finds the closest UTF-8 character boundary less than or equal to `index`.
#[inline]
pub fn floor_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut boundary = index;
    while !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}

/// Finds the closest UTF-8 character boundary greater than or equal to `index`.
#[inline]
pub fn ceil_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut boundary = index;
    while boundary < text.len() && !text.is_char_boundary(boundary) {
        boundary += 1;
    }
    boundary
}

#[decl_rils(core::str)]
mod native {
    use super::{Iter, Option, Range, String};

    /// An unsized UTF-8 string slice accessed through a shared reference `&str`.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[rils_impl(Eq, PartialEq, PartialOrd, Ord, Hash)]
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct Str(std::string::String);

    impl Str {
        /// Returns the UTF-8 byte length.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::len)]
        pub fn len(&self) -> usize {
            self.0.len()
        }

        /// Returns true when the string slice has no bytes.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::is_empty)]
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        /// Returns true when the substring is present.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::contains)]
        pub fn contains(&self, pattern: &str) -> bool {
            self.0.contains(pattern)
        }

        /// Tests the string prefix.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::starts_with)]
        pub fn starts_with(&self, prefix: &str) -> bool {
            self.0.starts_with(prefix)
        }

        /// Tests the string suffix.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::ends_with)]
        pub fn ends_with(&self, suffix: &str) -> bool {
            self.0.ends_with(suffix)
        }

        /// Returns the byte offset of the first match.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::find)]
        pub fn find(&self, pattern: &str) -> Option<usize> {
            match self.0.find(pattern) {
                Some(index) => Option::Some(index),
                None => Option::None,
            }
        }

        /// Returns the byte offset of the final match.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::rfind)]
        pub fn rfind(&self, pattern: &str) -> Option<usize> {
            match self.0.rfind(pattern) {
                Some(index) => Option::Some(index),
                None => Option::None,
            }
        }

        /// Returns a string slice without leading or trailing whitespace.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::trim)]
        pub fn trim(&self) -> &str {
            self.0.trim()
        }

        /// Returns a string slice without leading whitespace.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::trim_start)]
        pub fn trim_start(&self) -> &str {
            self.0.trim_start()
        }

        /// Returns a string slice without trailing whitespace.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::trim_end)]
        pub fn trim_end(&self) -> &str {
            self.0.trim_end()
        }

        /// Removes one matching prefix and returns the remaining slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::strip_prefix)]
        pub fn strip_prefix(&self, prefix: &str) -> Option<&str> {
            match self.0.strip_prefix(prefix) {
                Some(rest) => Option::Some(rest),
                None => Option::None,
            }
        }

        /// Removes one matching suffix and returns the remaining slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::strip_suffix)]
        pub fn strip_suffix(&self, suffix: &str) -> Option<&str> {
            match self.0.strip_suffix(suffix) {
                Some(rest) => Option::Some(rest),
                None => Option::None,
            }
        }

        /// Splits the string on the first occurrence of the delimiter.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::split_once)]
        pub fn split_once(&self, delimiter: &str) -> Option<(&str, &str)> {
            match self.0.split_once(delimiter) {
                Some(parts) => Option::Some(parts),
                None => Option::None,
            }
        }

        /// Iterates over borrowed substrings separated by the pattern.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::split)]
        #[rils_return(Iter<&str>)]
        pub fn split(&self, _pattern: &str) -> Iter<String> {
            Iter::from_generator(std::iter::empty())
        }

        /// Iterates over borrowed lines without their terminators.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::lines)]
        #[rils_return(Iter<&str>)]
        pub fn lines(&self) -> Iter<String> {
            Iter::from_generator(std::iter::empty())
        }

        /// Iterates over borrowed Unicode scalar values.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::chars)]
        pub fn chars(&self) -> Iter<char> {
            let source = self.0.clone();
            let mut offset = 0;
            Iter::from_generator(std::iter::from_fn(move || {
                let value = source.get(offset..)?.chars().next()?;
                offset += value.len_utf8();
                Some(value)
            }))
        }

        /// Iterates over borrowed UTF-8 bytes.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::bytes)]
        pub fn bytes(&self) -> Iter<u8> {
            let source = self.0.clone();
            let mut offset = 0;
            Iter::from_generator(std::iter::from_fn(move || {
                let value = source.as_bytes().get(offset).copied()?;
                offset += 1;
                Some(value)
            }))
        }

        /// Replaces every matching substring into a new owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::replace)]
        pub fn replace(&self, from: &str, to: &str) -> String {
            self.0.replace(from, to).into()
        }

        /// Returns the Unicode lowercase mapping as a new owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::to_lowercase)]
        pub fn to_lowercase(&self) -> String {
            self.0.to_lowercase().into()
        }

        /// Returns the Unicode uppercase mapping as a new owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::to_uppercase)]
        pub fn to_uppercase(&self) -> String {
            self.0.to_uppercase().into()
        }

        /// Repeats the string slice n times into a new owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::repeat)]
        pub fn repeat(&self, count: usize) -> String {
            self.0.repeat(count).into()
        }

        /// Copies this string slice into a new owned string.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::to_string)]
        pub fn to_string(&self) -> String {
            self.0.clone().into()
        }

        /// Returns a UTF-8 checked subslice for a half-open byte range, or None if out of bounds or not on char boundaries.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::get)]
        pub fn get(&self, range: Range<usize>) -> Option<&str> {
            let (start, end) = range.bounds();
            match self.0.get(start..end) {
                Some(slice) => Option::Some(slice),
                None => Option::None,
            }
        }

        /// Returns a read-only byte slice `&[u8]` viewing the UTF-8 bytes of this string slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::as_bytes)]
        pub fn as_bytes(&self) -> &[u8] {
            self.0.as_bytes()
        }

        /// Splits the string on the last occurrence of the delimiter.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::rsplit_once)]
        pub fn rsplit_once(&self, delimiter: &str) -> Option<(&str, &str)> {
            match self.0.rsplit_once(delimiter) {
                Some(parts) => Option::Some(parts),
                None => Option::None,
            }
        }

        /// Iterates over borrowed substrings separated by the pattern, in reverse order.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::rsplit)]
        #[rils_return(Iter<&str>)]
        pub fn rsplit(&self, _pattern: &str) -> Iter<String> {
            Iter::from_generator(std::iter::empty())
        }

        /// Iterates over borrowed substrings separated by Unicode whitespace.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::split_whitespace)]
        #[rils_return(Iter<&str>)]
        pub fn split_whitespace(&self) -> Iter<String> {
            Iter::from_generator(std::iter::empty())
        }

        /// Iterates over `(byte_index, char)` pairs of Unicode scalar values in this string slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::char_indices)]
        #[rils_return(Iter<(usize, char)>)]
        pub fn char_indices(&self) -> Iter<(usize, char)> {
            Iter::from_generator(std::iter::empty())
        }

        /// Iterates over disjoint `(byte_index, &str)` matches of `pattern` in this string slice.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::match_indices)]
        #[rils_return(Iter<(usize, &str)>)]
        pub fn match_indices(&self, _pattern: &str) -> Iter<(usize, String)> {
            Iter::from_generator(std::iter::empty())
        }

        /// Returns whether `index` lies on a UTF-8 character boundary (including `0` and `self.len()`).
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::is_char_boundary)]
        pub fn is_char_boundary(&self, index: usize) -> bool {
            self.0.is_char_boundary(index)
        }

        /// Finds the closest UTF-8 character boundary less than or equal to `index`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::floor_char_boundary)]
        pub fn floor_char_boundary(&self, index: usize) -> usize {
            super::floor_char_boundary(&self.0, index)
        }

        /// Finds the closest UTF-8 character boundary greater than or equal to `index`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::str_slice::context::ceil_char_boundary)]
        pub fn ceil_char_boundary(&self, index: usize) -> usize {
            super::ceil_char_boundary(&self.0, index)
        }
    }
}

pub use native::Str;
