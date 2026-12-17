//! Cross-platform lexical path manipulation (`core::path::PathBuf`) and runtime platform
//! separator helpers (`std::path`).

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

pub mod context;

#[decl_rils(core::path)]
mod path_buf {
    use super::super::{prelude::Option, string::String};

    /// An owned, mutable UTF-8 filesystem path.
    ///
    /// `PathBuf` performs pure lexical path manipulation using the executing platform's path
    /// conventions at runtime (Windows or Unix) without touching the filesystem. It dereferences
    /// to `str`, so `&path_buf` can be passed directly to APIs expecting `&str` such as
    /// `std::fs::read_to_string(&p)` or `std::process::Command::new(&p)`.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::path::PathBuf)]
    #[rils_impl(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    #[derive(Clone, Debug)]
    pub struct PathBuf(std::string::String);

    impl PartialEq for PathBuf {
        fn eq(&self, other: &Self) -> bool {
            self.as_path() == other.as_path()
        }
    }

    impl Eq for PathBuf {}

    impl PartialOrd for PathBuf {
        fn partial_cmp(&self, other: &Self) -> std::option::Option<std::cmp::Ordering> {
            std::option::Option::Some(self.cmp(other))
        }
    }

    impl Ord for PathBuf {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.as_path().cmp(other.as_path())
        }
    }

    impl std::hash::Hash for PathBuf {
        fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
            std::hash::Hash::hash(self.as_path(), state);
        }
    }

    #[rils_impl]
    impl Default for PathBuf {
        /// Creates an empty `PathBuf`.
        fn default() -> Self {
            Self(std::string::String::new())
        }
    }

    #[rils_impl]
    impl ::core::ops::Deref for PathBuf {
        type Target = str;

        /// Dereferences this `PathBuf` into its underlying `&str` representation.
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::path::context::as_str)]
        fn deref(&self) -> &str {
            self.0.as_str()
        }
    }

    impl PathBuf {
        pub(crate) fn from_std_string(text: std::string::String) -> Self {
            Self(text)
        }

        pub fn as_str_raw(&self) -> &str {
            self.0.as_str()
        }

        pub(crate) fn as_path(&self) -> &std::path::Path {
            std::path::Path::new(&self.0)
        }

        pub(crate) fn inner_mut(&mut self) -> &mut std::string::String {
            &mut self.0
        }

        /// Allocates an empty `PathBuf`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::new)]
        pub fn new() -> Self {
            Self(std::string::String::new())
        }

        /// Borrows the underlying UTF-8 path string without allocating.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::path::context::as_str)]
        pub fn as_str(&self) -> &str {
            self.0.as_str()
        }

        /// Consumes this `PathBuf` and returns its owned `string`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::into_string)]
        pub fn into_string(self) -> String {
            self.0.into()
        }

        /// Returns `true` if this path is empty.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::is_empty)]
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        /// Extends `self` with `path`.
        ///
        /// If `path` is absolute, it replaces the current path, matching Rust's `PathBuf::push`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::push)]
        pub fn push(&mut self, path: &str) {
            let mut next = std::path::PathBuf::from(&self.0);
            next.push(path);
            if let Ok(text) = next.into_os_string().into_string() {
                self.0 = text;
            }
        }

        /// Truncates `self` to `self.parent()`.
        ///
        /// Returns `false` and does nothing if `self.parent()` is `None`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::pop)]
        pub fn pop(&mut self) -> bool {
            let mut next = std::path::PathBuf::from(&self.0);
            let popped = next.pop();
            if popped && let Ok(text) = next.into_os_string().into_string() {
                self.0 = text;
            }
            popped
        }

        /// Updates `self.file_name()` to `file_name`.
        ///
        /// If `self.file_name()` was `None`, this is equivalent to calling `push`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::set_file_name)]
        pub fn set_file_name(&mut self, file_name: &str) {
            let mut next = std::path::PathBuf::from(&self.0);
            next.set_file_name(file_name);
            if let Ok(text) = next.into_os_string().into_string() {
                self.0 = text;
            }
        }

        /// Updates `self.extension()` to `extension`.
        ///
        /// Returns `false` and does nothing if `self.file_name()` is `None`. Passing an empty
        /// string removes the current extension.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::set_extension)]
        pub fn set_extension(&mut self, extension: &str) -> bool {
            let mut next = std::path::PathBuf::from(&self.0);
            let updated = next.set_extension(extension);
            if updated && let Ok(text) = next.into_os_string().into_string() {
                self.0 = text;
            }
            updated
        }

        /// Truncates this `PathBuf` to an empty path.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::clear)]
        pub fn clear(&mut self) {
            self.0.clear();
        }

        /// Creates an owned `PathBuf` with `path` adjoined to `self`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::join)]
        pub fn join(&self, path: &str) -> Self {
            let joined = self.as_path().join(path);
            Self(joined.into_os_string().into_string().unwrap_or_default())
        }

        /// Creates an owned `PathBuf` like `self` but with the given file name.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::with_file_name)]
        pub fn with_file_name(&self, file_name: &str) -> Self {
            let updated = self.as_path().with_file_name(file_name);
            Self(updated.into_os_string().into_string().unwrap_or_default())
        }

        /// Creates an owned `PathBuf` like `self` but with the given extension.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::with_extension)]
        pub fn with_extension(&self, extension: &str) -> Self {
            let updated = self.as_path().with_extension(extension);
            Self(updated.into_os_string().into_string().unwrap_or_default())
        }

        /// Returns the path without its final component, if there is one.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::parent)]
        pub fn parent(&self) -> Option<Self> {
            match self.as_path().parent().and_then(std::path::Path::to_str) {
                std::option::Option::Some(parent) => Option::Some(Self(parent.to_owned())),
                std::option::Option::None => Option::None,
            }
        }

        /// Returns the final component of the path if it is a normal file name.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::path::context::file_name)]
        pub fn file_name(&self) -> Option<&str> {
            match self.as_path().file_name().and_then(std::ffi::OsStr::to_str) {
                std::option::Option::Some(name) => Option::Some(name),
                std::option::Option::None => Option::None,
            }
        }

        /// Extracts the non-extension portion of `self.file_name()`.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::path::context::file_stem)]
        pub fn file_stem(&self) -> Option<&str> {
            match self.as_path().file_stem().and_then(std::ffi::OsStr::to_str) {
                std::option::Option::Some(stem) => Option::Some(stem),
                std::option::Option::None => Option::None,
            }
        }

        /// Extracts the extension of `self.file_name()`, without the leading dot.
        #[export_rils]
        #[rils_receiver_only_borrow]
        #[rils_context(rils_stdlib::stdlib::path::context::extension)]
        pub fn extension(&self) -> Option<&str> {
            match self.as_path().extension().and_then(std::ffi::OsStr::to_str) {
                std::option::Option::Some(ext) => Option::Some(ext),
                std::option::Option::None => Option::None,
            }
        }

        /// Returns `true` if the path is absolute on the executing platform.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::is_absolute)]
        pub fn is_absolute(&self) -> bool {
            self.as_path().is_absolute()
        }

        /// Returns `true` if the path is relative on the executing platform.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::is_relative)]
        pub fn is_relative(&self) -> bool {
            self.as_path().is_relative()
        }

        /// Returns `true` if the path has a root component.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::has_root)]
        pub fn has_root(&self) -> bool {
            self.as_path().has_root()
        }

        /// Determines whether `base` is a component-wise prefix of `self`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::starts_with)]
        pub fn starts_with(&self, base: &str) -> bool {
            self.as_path().starts_with(base)
        }

        /// Determines whether `child` is a component-wise suffix of `self`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::ends_with)]
        pub fn ends_with(&self, child: &str) -> bool {
            self.as_path().ends_with(child)
        }

        /// Returns a path that, when joined onto `base`, yields `self`, or `None` if `base` is
        /// not a component-wise prefix of `self`.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::strip_prefix)]
        pub fn strip_prefix(&self, base: &str) -> Option<Self> {
            match self
                .as_path()
                .strip_prefix(base)
                .ok()
                .and_then(std::path::Path::to_str)
            {
                std::option::Option::Some(rest) => Option::Some(Self(rest.to_owned())),
                std::option::Option::None => Option::None,
            }
        }

        /// Returns the normalized path components as owned strings.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::components)]
        pub fn components(&self) -> Vec<String> {
            self.as_path()
                .components()
                .filter_map(|component| component.as_os_str().to_str().map(String::from))
                .collect()
        }

        /// Returns `self` followed by each of its parent paths up to the root or empty path.
        #[export_rils]
        #[rils_context(rils_stdlib::stdlib::path::context::ancestors)]
        pub fn ancestors(&self) -> Vec<Self> {
            self.as_path()
                .ancestors()
                .filter_map(|ancestor| ancestor.to_str().map(|s| Self(s.to_owned())))
                .collect()
        }
    }

    /// Creates a `PathBuf` from a string slice.
    #[rils_source_impl]
    impl core::convert::From<&str> for core::path::PathBuf {
        fn from(value: &str) -> core::path::PathBuf {
            let mut path = core::path::PathBuf::new();
            path.push(value);
            path
        }
    }

    /// Creates a `PathBuf` from an owned `string`.
    #[rils_source_impl]
    impl core::convert::From<string> for core::path::PathBuf {
        fn from(value: string) -> core::path::PathBuf {
            let mut path = core::path::PathBuf::new();
            path.push(&value);
            path
        }
    }

    /// Converts a `PathBuf` into its owned `string`.
    #[rils_source_impl]
    impl core::convert::From<core::path::PathBuf> for string {
        fn from(value: core::path::PathBuf) -> string {
            value.into_string()
        }
    }
}

#[decl_rils(std::path)]
#[rils_context_entry(
    std::path::main_separator,
    rils_stdlib::stdlib::path::context::main_separator
)]
#[rils_context_entry(
    std::path::is_separator,
    rils_stdlib::stdlib::path::context::is_separator
)]
mod native {}

pub use path_buf::PathBuf;

fn is_path_buf(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty()
                && (name == "PathBuf"
                    || name == "core::path::PathBuf"
                    || name == "std::path::PathBuf")
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_path_buf(ty)
}

fn format_path_buf(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for PathBuf".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for PathBuf".into());
    }
    let rendered = view.with_rust::<PathBuf, _>(|path| match spec.kind {
        FormatKind::Display => path.as_str_raw().to_owned(),
        FormatKind::Debug => format!("{:?}", path.as_str_raw()),
        _ => unreachable!(),
    })?;
    Ok(formatter.write_str(&rendered))
}

pub const NATIVE_EQUALITY_PATH_BUF: rils_native::EqualityRegistration =
    rils_native::EqualityRegistration::of::<PathBuf>();
pub const NATIVE_COMPARISON_PATH_BUF: rils_native::ComparisonRegistration =
    rils_native::ComparisonRegistration::of::<PathBuf>();
pub const NATIVE_HASH_PATH_BUF: rils_native::HashRegistration =
    rils_native::HashRegistration::of::<PathBuf>();
pub const NATIVE_FORMAT_PATH_BUF: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_path_buf(layout.rils_type()),
        format_path_buf,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug) && is_path_buf(ty)).then(Vec::new)
    });
