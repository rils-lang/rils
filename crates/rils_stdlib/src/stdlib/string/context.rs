//! Context-backed implementations of `core::string::string` inherent & trait methods.

use rils_native::NativeCallContext;
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

use super::String as RilsString;
use crate::stdlib::str_slice::context::with_text;

fn publish_unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn publish_string<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <RilsString as From<std::string::String>>::from(value),
    )?)
}

pub fn new<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("string::new expects 0 arguments".to_owned().into());
    }
    publish_string(context, std::string::String::new())
}

pub fn from<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [value] = arguments else {
        return Err("string::from expects 1 argument".to_owned().into());
    };
    let owned = context.read(value, |read| with_text(&read, str::to_owned))?;
    publish_string(context, owned)
}

pub fn as_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("string::as_str expects 1 argument".to_owned().into());
    };
    let len = context.read(receiver, |read| with_text(&read, str::len))?;
    context.slice_str(receiver, 0, len)
}

pub fn push<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, ch] = arguments else {
        return Err("string::push expects 2 arguments".to_owned().into());
    };
    let ch = context.read(ch, |read| read.with_rust::<char, _>(|c| *c))?;
    context.with_mut::<RilsString, _>(receiver, |text| text.push(ch))?;
    publish_unit(context)
}

pub fn push_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, suffix] = arguments else {
        return Err("string::push_str expects 2 arguments".to_owned().into());
    };
    let suffix = context.read(suffix, |read| with_text(&read, str::to_owned))?;
    context.with_mut::<RilsString, _>(receiver, |text| text.push_str(&suffix))?;
    publish_unit(context)
}

pub fn clear<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("string::clear expects 1 argument".to_owned().into());
    };
    context.with_mut::<RilsString, _>(receiver, RilsString::clear)?;
    publish_unit(context)
}

pub fn add<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
) -> Result<C::Value, C::Error> {
    let [lhs, rhs] = arguments.as_slice() else {
        return Err("string::Add::add expects 2 arguments".to_owned().into());
    };
    let combined = context.read_pair(lhs, rhs, |left, right| {
        with_text(&left, |left| {
            with_text(&right, |right| {
                let mut out = std::string::String::with_capacity(left.len() + right.len());
                out.push_str(left);
                out.push_str(right);
                out
            })
        })?
    })?;
    publish_string(context, combined)
}
