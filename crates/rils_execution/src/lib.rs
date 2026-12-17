//! Shared dynamic values, storage, builtins, and execution services for Rils backends.
//!
//! Top-level re-exports form the public execution value/host boundary. The
//! `#[doc(hidden)]` submodules are internal workspace plumbing shared by
//! `rils_runtime` and `rils_bytecode`.

#[doc(hidden)]
pub mod constant_data;
mod declaration;
#[doc(hidden)]
pub mod environment;
#[doc(hidden)]
pub mod formatting;
mod host_value;
#[doc(hidden)]
pub mod iteration;
mod limits;
#[doc(hidden)]
pub mod native_arguments;
#[doc(hidden)]
pub mod numeric;
#[doc(hidden)]
pub mod output;
#[doc(hidden)]
pub mod patterns;
#[doc(hidden)]
pub mod runtime_builtins;
#[doc(hidden)]
pub mod runtime_type;
#[doc(hidden)]
pub mod standard_library;
#[doc(hidden)]
pub mod value;

mod ast {
    pub(crate) use rils_frontend::ast::*;
}
mod source {
    pub(crate) use rils_frontend::source::*;
}
mod types {
    pub(crate) use rils_frontend::types::*;
}

pub use host_value::{RilsHostType, RilsValue};
pub use limits::ExecutionLimits;
pub use output::{HostFormatKind, HostFormatSpec, HostValueFormatter, OutputHandler};
pub use rils_frontend::{FloatType, FunctionSignature, IntegerType, RuntimeValue, Type};
#[doc(hidden)]
pub use rils_stdlib::stdlib::env::{EnvConfig, with_env_config};
#[doc(hidden)]
pub use rils_stdlib::stdlib::process::decode_exit_error;
pub use value::Value;
