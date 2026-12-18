//! Runtime-evaluated platform metadata functions in `std::env`.
//!
//! These are intentionally evaluated at execution time on the host executing the program
//! (never folded at compile time into `.rilsbc`), so compiled bytecode stays portable across
//! operating systems and CPU architectures.

use rils_native::NativeCallContext;
use rils_syntax::Type;
use rils_value::DynamicValue;

use crate::stdlib::string::String as RilsString;

fn publish_const_str<C: NativeCallContext>(
    context: &C,
    arguments: &[C::Value],
    name: &str,
    value: &str,
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err(format!("std::env::{name} expects 0 arguments").into());
    }
    context.publish(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <RilsString as From<std::string::String>>::from(value.to_owned()),
    )?)
}

pub fn os<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(context, arguments, "os", std::env::consts::OS)
}

pub fn family<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(context, arguments, "family", std::env::consts::FAMILY)
}

pub fn arch<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(context, arguments, "arch", std::env::consts::ARCH)
}

pub fn exe_suffix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(
        context,
        arguments,
        "exe_suffix",
        std::env::consts::EXE_SUFFIX,
    )
}

pub fn dll_prefix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(
        context,
        arguments,
        "dll_prefix",
        std::env::consts::DLL_PREFIX,
    )
}

pub fn dll_suffix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(
        context,
        arguments,
        "dll_suffix",
        std::env::consts::DLL_SUFFIX,
    )
}

pub fn dll_extension<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    publish_const_str(
        context,
        arguments,
        "dll_extension",
        std::env::consts::DLL_EXTENSION,
    )
}
