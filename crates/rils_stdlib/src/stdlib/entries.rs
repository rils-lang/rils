//! Basic entry-point behavior, shared by every execution backend.
use rils_native::NativeCallContext;
use rils_stdlib_macros::decl_rils;
use rils_syntax::{Type, format::FormatSpec};
use rils_value::DynamicValue;

#[decl_rils(core)]
#[rils_context_entry(core::assert, rils_stdlib::stdlib::entries::assert)]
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

pub fn print<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, false)
}

pub fn println<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    output(context, arguments, true)
}

fn output<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
    newline: bool,
) -> Result<C::Value, C::Error> {
    let text = if arguments.is_empty() && newline {
        String::new()
    } else {
        let format = arguments
            .first()
            .ok_or_else(|| C::Error::from("output requires a format string".to_owned()))?;
        let format = context.read(format, |read| {
            read.with_rust::<super::string::String, _>(|text| text.as_ref().clone())
                .or_else(|_| read.with_rust::<String, _>(Clone::clone))
        })?;
        super::fmt::format_arguments_with(&format, &arguments[1..], |value, spec| {
            context.format_value(value, spec)
        })?
    };
    context.write_output(&text, newline)?;
    unit(context)
}
