//! Basic entry-point behavior, shared by every execution backend.
use rils_native::NativeCallContext;
use rils_stdlib_macros::decl_rils;
use rils_syntax::{Type, format::FormatSpec};
use rils_value::DynamicValue;

#[decl_rils(core)]
#[rils_context_entry(core::assert, rils_stdlib::stdlib::entries::assert)]
#[rils_context_entry(core::format, rils_stdlib::stdlib::entries::format)]
mod declarations {}

fn unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(context.layout(&Type::Unit)?, ())?)
}

pub fn assert<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let Some(condition) = arguments.first() else {
        return Err("`assert` expects at least one argument".to_owned().into());
    };
    let condition = context
        .read(condition, |read| read.with_rust::<bool, _>(|value| *value))
        .map_err(|_| {
            C::Error::from(format!(
                "`assert` expects bool, found {}",
                context.type_name(condition)
            ))
        })?;
    if condition {
        return unit(context);
    }
    let message = match arguments.get(1) {
        Some(message) => context.format_value(message, &FormatSpec::default())?,
        None => "assertion failed".into(),
    };
    Err(message.into())
}

pub fn format<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let text = format_arguments(context, arguments)?;
    context.publish(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <super::string::String as From<String>>::from(text),
    )?)
}

pub fn print<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, false, false)
}

pub fn println<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, true, false)
}

pub fn eprint<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, false, true)
}

pub fn eprintln<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, true, true)
}

fn format_arguments<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<String, C::Error> {
    let format = arguments
        .first()
        .ok_or_else(|| C::Error::from("format requires a format string".to_owned()))?;
    let format = context.read(format, |read| {
        super::str_slice::context::with_text(&read, str::to_owned)
    })?;
    super::fmt::format_arguments_with(&format, &arguments[1..], |value, spec| {
        context.format_value(value, spec)
    })
}

fn output<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
    newline: bool,
    stderr: bool,
) -> Result<C::Value, C::Error> {
    let text = if arguments.is_empty() && newline {
        String::new()
    } else {
        format_arguments(context, arguments)?
    };
    if stderr {
        context.write_error_output(&text, newline)?;
    } else {
        context.write_output(&text, newline)?;
    }
    unit(context)
}
