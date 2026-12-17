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

pub fn from_utf8<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [bytes] = arguments else {
        return Err("string::from_utf8 expects 1 argument".to_owned().into());
    };
    let bytes =
        crate::stdlib::process::context::read_byte_slice(context, bytes, "string::from_utf8")?;
    let encoded = match std::string::String::from_utf8(bytes) {
        Ok(text) => Ok(DynamicValue::from_rust(
            context.layout(&Type::String)?,
            <RilsString as From<std::string::String>>::from(text),
        )?),
        Err(error) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            error.to_string(),
        )),
    };
    crate::stdlib::process::context::publish_io_result(context, Type::String, encoded)
}

pub fn from_utf8_lossy<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [bytes] = arguments else {
        return Err("string::from_utf8_lossy expects 1 argument"
            .to_owned()
            .into());
    };
    let bytes = crate::stdlib::process::context::read_byte_slice(
        context,
        bytes,
        "string::from_utf8_lossy",
    )?;
    let owned = std::string::String::from_utf8_lossy(&bytes).into_owned();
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

fn read_usize<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<usize, C::Error> {
    context.read(value, |read| {
        read.with_rust::<usize, _>(|n| *n)
            .or_else(|_| read.with_rust::<super::super::integer::Number<usize>, _>(|n| n.0))
    })
}

pub fn with_capacity<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [capacity] = arguments else {
        return Err("string::with_capacity expects 1 argument".to_owned().into());
    };
    let capacity = read_usize(context, capacity)?;
    publish_string(context, std::string::String::with_capacity(capacity))
}

pub fn capacity<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("string::capacity expects 1 argument".to_owned().into());
    };
    let cap = context.read(receiver, |read| {
        read.with_rust::<RilsString, _>(RilsString::capacity)
            .or_else(|_| read.with_rust::<std::string::String, _>(std::string::String::capacity))
    })?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<usize>(Type::USIZE),
        cap,
    )?)
}

pub fn reserve<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, additional] = arguments else {
        return Err("string::reserve expects 2 arguments".to_owned().into());
    };
    let additional = read_usize(context, additional)?;
    context.with_mut::<RilsString, _>(receiver, |text| text.reserve(additional))?;
    publish_unit(context)
}

pub fn shrink_to_fit<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("string::shrink_to_fit expects 1 argument".to_owned().into());
    };
    context.with_mut::<RilsString, _>(receiver, RilsString::shrink_to_fit)?;
    publish_unit(context)
}

pub fn pop<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("string::pop expects 1 argument".to_owned().into());
    };
    let popped = context.with_mut::<RilsString, _>(receiver, |text| match text.pop() {
        super::super::prelude::Option::Some(ch) => Some(ch),
        super::super::prelude::Option::None => None,
    })?;
    let layout = context.layout(&Type::Option(Box::new(Type::Char)))?;
    let encoded = match popped {
        Some(ch) => {
            let item = DynamicValue::from_rust(DynamicLayout::copy_of::<char>(Type::Char), ch)?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

pub fn truncate<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, new_len] = arguments else {
        return Err("string::truncate expects 2 arguments".to_owned().into());
    };
    let new_len = read_usize(context, new_len)?;
    context
        .with_mut::<RilsString, _>(receiver, |text| {
            let s = text.as_str();
            if new_len < s.len() && !s.is_char_boundary(new_len) {
                return Err(format!(
                    "byte index {new_len} is not a char boundary in string of length {}",
                    s.len()
                ));
            }
            text.truncate(new_len);
            Ok(())
        })?
        .map_err(C::Error::from)?;
    publish_unit(context)
}

pub fn insert<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, idx, ch] = arguments else {
        return Err("string::insert expects 3 arguments".to_owned().into());
    };
    let idx = read_usize(context, idx)?;
    let ch = context.read(ch, |read| read.with_rust::<char, _>(|c| *c))?;
    context
        .with_mut::<RilsString, _>(receiver, |text| {
            let s = text.as_str();
            if idx > s.len() {
                return Err(format!(
                    "insertion index {idx} is out of bounds for string of length {}",
                    s.len()
                ));
            }
            if !s.is_char_boundary(idx) {
                return Err(format!(
                    "byte index {idx} is not a char boundary in string of length {}",
                    s.len()
                ));
            }
            text.insert(idx, ch);
            Ok(())
        })?
        .map_err(C::Error::from)?;
    publish_unit(context)
}

pub fn insert_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, idx, value] = arguments else {
        return Err("string::insert_str expects 3 arguments".to_owned().into());
    };
    let idx = read_usize(context, idx)?;
    let value = context.read(value, |read| with_text(&read, str::to_owned))?;
    context
        .with_mut::<RilsString, _>(receiver, |text| {
            let s = text.as_str();
            if idx > s.len() {
                return Err(format!(
                    "insertion index {idx} is out of bounds for string of length {}",
                    s.len()
                ));
            }
            if !s.is_char_boundary(idx) {
                return Err(format!(
                    "byte index {idx} is not a char boundary in string of length {}",
                    s.len()
                ));
            }
            text.insert_str(idx, &value);
            Ok(())
        })?
        .map_err(C::Error::from)?;
    publish_unit(context)
}

pub fn remove<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, idx] = arguments else {
        return Err("string::remove expects 2 arguments".to_owned().into());
    };
    let idx = read_usize(context, idx)?;
    let removed = context
        .with_mut::<RilsString, _>(receiver, |text| {
            let s = text.as_str();
            if idx >= s.len() {
                return Err(format!(
                    "removal index {idx} is out of bounds for string of length {}",
                    s.len()
                ));
            }
            if !s.is_char_boundary(idx) {
                return Err(format!(
                    "byte index {idx} is not a char boundary in string of length {}",
                    s.len()
                ));
            }
            Ok(text.remove(idx))
        })?
        .map_err(C::Error::from)?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<char>(Type::Char),
        removed,
    )?)
}

pub fn split_off<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, at] = arguments else {
        return Err("string::split_off expects 2 arguments".to_owned().into());
    };
    let at = read_usize(context, at)?;
    let tail = context
        .with_mut::<RilsString, _>(receiver, |text| {
            let s = text.as_str();
            if at > s.len() {
                return Err(format!(
                    "split index {at} is out of bounds for string of length {}",
                    s.len()
                ));
            }
            if !s.is_char_boundary(at) {
                return Err(format!(
                    "byte index {at} is not a char boundary in string of length {}",
                    s.len()
                ));
            }
            Ok(text.split_off(at))
        })?
        .map_err(C::Error::from)?;
    publish_string(context, std::string::String::from(tail))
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
