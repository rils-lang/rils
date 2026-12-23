//! Host-provided IO error types.

use rils_stdlib_macros::decl_rils;

/// Default embedding output channel, replaceable by the host application.
pub fn default_output(text: &str, newline: bool) -> std::result::Result<(), std::string::String> {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .map_err(|error| error.to_string())?;
    if newline {
        stdout.write_all(b"\n").map_err(|error| error.to_string())?;
    }
    stdout.flush().map_err(|error| error.to_string())
}

/// Default embedding error output channel, replaceable by the host application.
pub fn default_error_output(
    text: &str,
    newline: bool,
) -> std::result::Result<(), std::string::String> {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    stderr
        .write_all(text.as_bytes())
        .map_err(|error| error.to_string())?;
    if newline {
        stderr.write_all(b"\n").map_err(|error| error.to_string())?;
    }
    stderr.flush().map_err(|error| error.to_string())
}

#[decl_rils(std::io)]
#[rils_context_entry(std::io::print, rils_stdlib::stdlib::entries::print)]
#[rils_context_entry(std::io::println, rils_stdlib::stdlib::entries::println)]
#[rils_context_entry(std::io::eprint, rils_stdlib::stdlib::entries::eprint)]
#[rils_context_entry(std::io::eprintln, rils_stdlib::stdlib::entries::eprintln)]
mod native {
    use super::super::prelude::Result;
    use std::io::Write;

    /// Portable categories for standard IO and filesystem failures.
    #[rils_enum]
    pub enum ErrorKind {
        /// The requested path or resource does not exist.
        NotFound,
        /// Access was denied by the host platform.
        PermissionDenied,
        /// A resource already exists at the requested location.
        AlreadyExists,
        /// An argument is not valid for the requested operation.
        InvalidInput,
        /// Input data is malformed or otherwise invalid.
        InvalidData,
        /// The operation did not finish before its deadline.
        TimedOut,
        /// The operation was interrupted and may be retried.
        Interrupted,
        /// Input ended before the requested data was available.
        UnexpectedEof,
        /// A write operation could not make progress.
        WriteZero,
        /// An error without a more specific portable category.
        Other,
    }

    /// An error returned by a standard IO or filesystem operation.
    #[rils_struct]
    pub struct Error {
        /// The portable category of the error.
        pub kind: std::io::ErrorKind,
        /// A human-readable description.
        pub message: std::string::String,
        /// The related filesystem path, when one is available.
        pub path: std::option::Option<std::string::String>,
    }

    fn error(source: std::io::Error) -> Error {
        Error {
            kind: source.kind(),
            message: source.to_string(),
            path: None,
        }
    }

    fn write_text(text: &str) -> Result<(), Error> {
        match std::io::stdout().lock().write_all(text.as_bytes()) {
            Ok(()) => Result::Ok(()),
            Err(source) => Result::Err(error(source)),
        }
    }

    /// Reads one line from standard input.
    #[rils_fn]
    pub fn read_line() -> Result<rils_stdlib::stdlib::string::String, rils_stdlib::stdlib::io::Error>
    {
        let mut line = std::string::String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(_) => Result::Ok(line.into()),
            Err(source) => Result::Err(error(source)),
        }
    }

    /// Writes a value to standard output.
    #[rils_fn]
    pub fn write<T: std::fmt::Display>(value: T) -> Result<(), rils_stdlib::stdlib::io::Error> {
        let text = value.to_string();
        write_text(&text)
    }

    /// Writes a value and a newline.
    #[rils_fn]
    pub fn write_line<T: std::fmt::Display>(
        value: T,
    ) -> Result<(), rils_stdlib::stdlib::io::Error> {
        let mut text = value.to_string();
        text.push('\n');
        write_text(&text)
    }

    /// Flushes standard output.
    #[rils_fn]
    pub fn flush() -> Result<(), rils_stdlib::stdlib::io::Error> {
        match std::io::stdout().lock().flush() {
            Ok(()) => Result::Ok(()),
            Err(source) => Result::Err(error(source)),
        }
    }

    /// Formats a `std::io::Error` into a human-readable `string` (including its path when present).
    #[rils_source_impl]
    impl core::convert::From<std::io::Error> for string {
        fn from(value: std::io::Error) -> string {
            match value.path {
                core::option::Option::Some(path) => {
                    let mut out = path;
                    out.push_str(": ");
                    out.push_str(&value.message);
                    out
                }
                core::option::Option::None => value.message,
            }
        }
    }
}

pub use super::entries::{eprint, eprintln, print, println};
pub use native::{Error, ErrorKind, flush, read_line, write, write_line};

impl crate::native::bridge::NativeOutput for std::io::ErrorKind {
    fn output_type() -> crate::Type {
        <ErrorKind as crate::native::bridge::NativeOutput>::output_type()
    }
    fn prepare(
        context: &impl crate::native::bridge::OutputContext,
    ) -> std::result::Result<crate::native::bridge::OutputPlan<Self>, std::string::String> {
        let native = context.plan::<ErrorKind>()?;
        Ok(crate::native::bridge::OutputPlan::new(
            native.layout()?,
            move |value, _| {
                let kind = match value {
                    Self::NotFound => ErrorKind::NotFound,
                    Self::PermissionDenied => ErrorKind::PermissionDenied,
                    Self::AlreadyExists => ErrorKind::AlreadyExists,
                    Self::InvalidInput => ErrorKind::InvalidInput,
                    Self::InvalidData => ErrorKind::InvalidData,
                    Self::TimedOut => ErrorKind::TimedOut,
                    Self::Interrupted => ErrorKind::Interrupted,
                    Self::UnexpectedEof => ErrorKind::UnexpectedEof,
                    Self::WriteZero => ErrorKind::WriteZero,
                    _ => ErrorKind::Other,
                };
                native.encode(kind)
            },
        ))
    }
}
