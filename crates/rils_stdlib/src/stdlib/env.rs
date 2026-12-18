//! Process environment and command-line argument access implemented by the host.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use rils_stdlib_macros::decl_rils;
use rils_syntax::{
    Type,
    format::{FormatKind, FormatSpec},
};

pub mod context;

/// Scoped host overrides for `std::env` queries, avoiding process-wide mutation.
#[derive(Clone, Debug, Default)]
pub struct EnvConfig {
    pub args: Option<Rc<[std::string::String]>>,
    pub vars: Option<Rc<BTreeMap<std::string::String, std::string::String>>>,
}

thread_local! {
    static ACTIVE_ENV: RefCell<Vec<EnvConfig>> = const { RefCell::new(Vec::new()) };
}

/// Runs `run` with `config` active on the current thread, restoring any previous
/// configuration automatically when the scope exits (including on unwind).
pub fn with_env_config<R>(config: &EnvConfig, run: impl FnOnce() -> R) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE_ENV.with(|stack| {
                stack.borrow_mut().pop();
            });
        }
    }
    ACTIVE_ENV.with(|stack| stack.borrow_mut().push(config.clone()));
    let _guard = Guard;
    run()
}

fn current_args() -> Vec<std::string::String> {
    if let Some(configured) = ACTIVE_ENV.with(|stack| {
        stack
            .borrow()
            .last()
            .and_then(|config| config.args.as_ref().map(|args| args.to_vec()))
    }) {
        return configured;
    }
    std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn current_var(key: &str) -> super::prelude::Result<super::string::String, VarError> {
    if let Some(configured) =
        ACTIVE_ENV.with(|stack| stack.borrow().last().and_then(|config| config.vars.clone()))
    {
        return match configured.get(key) {
            Some(value) => super::prelude::Result::Ok(value.clone().into()),
            None => super::prelude::Result::Err(VarError::NotPresent),
        };
    }
    match std::env::var(key) {
        Ok(value) => super::prelude::Result::Ok(value.into()),
        Err(std::env::VarError::NotPresent) => super::prelude::Result::Err(VarError::NotPresent),
        Err(std::env::VarError::NotUnicode(_)) => super::prelude::Result::Err(VarError::NotUnicode),
    }
}

fn current_vars() -> Vec<(std::string::String, std::string::String)> {
    if let Some(configured) =
        ACTIVE_ENV.with(|stack| stack.borrow().last().and_then(|config| config.vars.clone()))
    {
        return configured
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
    }
    let mut entries = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect::<Vec<_>>();
    entries.sort();
    entries
}

#[decl_rils(std::env)]
mod var_error {
    /// Errors returned when reading an environment variable.
    #[rils_enum]
    #[rils_impl(Clone, Copy, PartialEq, Eq, Hash)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum VarError {
        /// The specified environment variable was not present in the current environment.
        NotPresent,
        /// The specified environment variable was found, but it did not contain valid UTF-8 data.
        NotUnicode,
    }

    /// Formats a `std::env::VarError` into an owned `string`.
    #[rils_source_impl]
    impl core::convert::From<std::env::VarError> for string {
        fn from(value: std::env::VarError) -> string {
            match value {
                std::env::VarError::NotPresent => "environment variable not present".to_string(),
                std::env::VarError::NotUnicode => {
                    "environment variable was not valid unicode".to_string()
                }
            }
        }
    }
}

#[decl_rils(std::env)]
mod native {
    use super::super::{prelude::Result, string::String};
    use crate::stdlib::io::Error;

    fn io_error(cause: std::io::Error) -> Error {
        Error {
            kind: cause.kind(),
            message: cause.to_string(),
            path: None,
        }
    }

    /// Returns the command-line arguments passed to the current script.
    #[rils_fn]
    pub fn args() -> Vec<String> {
        super::current_args().into_iter().map(Into::into).collect()
    }

    /// Fetches the environment variable `key` from the current process or host environment.
    #[rils_fn]
    pub fn var(key: &str) -> Result<String, rils_stdlib::stdlib::env::VarError> {
        super::current_var(key)
    }

    /// Returns all valid UTF-8 environment variables as sorted `(key, value)` pairs.
    #[rils_fn]
    pub fn vars() -> Vec<(String, String)> {
        super::current_vars()
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect()
    }

    /// Returns the current working directory as a UTF-8 path string.
    #[rils_fn]
    pub fn current_dir() -> Result<String, rils_stdlib::stdlib::io::Error> {
        match std::env::current_dir() {
            Ok(path) => match path.to_str() {
                Some(text) => Result::Ok(String::from(text)),
                None => Result::Err(io_error(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "current directory path is not valid UTF-8",
                ))),
            },
            Err(cause) => Result::Err(io_error(cause)),
        }
    }

    /// Returns the path of a temporary directory.
    #[rils_fn]
    pub fn temp_dir() -> String {
        std::env::temp_dir().to_string_lossy().into_owned().into()
    }

    /// Returns the full filesystem path of the current running executable.
    #[rils_fn]
    pub fn current_exe() -> Result<String, rils_stdlib::stdlib::io::Error> {
        match std::env::current_exe() {
            Ok(path) => match path.to_str() {
                Some(text) => Result::Ok(String::from(text)),
                None => Result::Err(io_error(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "current executable path is not valid UTF-8",
                ))),
            },
            Err(cause) => Result::Err(io_error(cause)),
        }
    }
}

#[decl_rils(std::env)]
#[rils_context_entry(std::env::os, rils_stdlib::stdlib::env::context::os)]
#[rils_context_entry(std::env::family, rils_stdlib::stdlib::env::context::family)]
#[rils_context_entry(std::env::arch, rils_stdlib::stdlib::env::context::arch)]
#[rils_context_entry(std::env::exe_suffix, rils_stdlib::stdlib::env::context::exe_suffix)]
#[rils_context_entry(std::env::dll_prefix, rils_stdlib::stdlib::env::context::dll_prefix)]
#[rils_context_entry(std::env::dll_suffix, rils_stdlib::stdlib::env::context::dll_suffix)]
#[rils_context_entry(
    std::env::dll_extension,
    rils_stdlib::stdlib::env::context::dll_extension
)]
mod platform_entries {}

pub use native::{args, current_dir, current_exe, temp_dir, var, vars};
pub use var_error::VarError;

fn is_var_error(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named { name, arguments }
            if arguments.is_empty() && (name == "VarError" || name == "std::env::VarError")
    )
}

pub(crate) fn handles_format(ty: &Type) -> bool {
    is_var_error(ty)
}

fn format_var_error(
    view: &rils_value::DynamicValueRef<'_>,
    formatter: &mut std::fmt::Formatter<'_>,
    spec: &FormatSpec,
    _child: rils_native::FormatChild<'_>,
) -> std::result::Result<std::fmt::Result, std::string::String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("unsupported format kind for VarError".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported for VarError".into());
    }
    let text = match (spec.kind, view.variant_index()?) {
        (FormatKind::Debug, 0) => "NotPresent",
        (FormatKind::Debug, 1) => "NotUnicode",
        (FormatKind::Display, 0) => "environment variable not found",
        (FormatKind::Display, 1) => "environment variable was not valid unicode",
        _ => return Err("invalid VarError variant".into()),
    };
    Ok(formatter.write_str(text))
}

pub const NATIVE_FORMAT_VAR_ERROR: rils_native::FormatRegistration =
    rils_native::FormatRegistration::view(
        |layout| is_var_error(layout.rils_type()),
        format_var_error,
    )
    .with_capability(|ty, kind| {
        (matches!(kind, FormatKind::Display | FormatKind::Debug) && is_var_error(ty)).then(Vec::new)
    });
