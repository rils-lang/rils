//! Context-backed implementations of `core::str` methods shared across execution backends.

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

use super::super::{range::Range, string::String as RilsString};

/// Borrow UTF-8 bytes from either a `&str` slice or an owned `string` without allocating.
pub(crate) fn with_text<R>(
    read: &NativeRead<'_>,
    callback: impl FnOnce(&str) -> R,
) -> Result<R, String> {
    if let Some(text) = read.as_str() {
        return Ok(callback(text));
    }
    let mut callback = Some(callback);
    read.with_rust::<RilsString, _>(|text| callback.take().unwrap()(text.as_str()))
        .or_else(|_| read.with_rust::<String, _>(|text| callback.take().unwrap()(text.as_str())))
}

fn publish_bool<C: NativeCallContext>(context: &C, value: bool) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(Type::Bool),
        value,
    )?)
}

fn publish_usize<C: NativeCallContext>(context: &C, value: usize) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<usize>(Type::USIZE),
        value,
    )?)
}

fn publish_string<C: NativeCallContext>(context: &C, value: String) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <RilsString as From<String>>::from(value),
    )?)
}

fn publish_option_usize<C: NativeCallContext>(
    context: &C,
    value: Option<usize>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Option(Box::new(Type::USIZE)))?;
    let encoded = match value {
        Some(index) => {
            let item =
                DynamicValue::from_rust(DynamicLayout::copy_of::<usize>(Type::USIZE), index)?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

fn publish_option_str<C: NativeCallContext>(
    context: &mut C,
    value: Option<C::Value>,
) -> Result<C::Value, C::Error> {
    let str_ref_ty = Type::str_ref();
    let option_ty = Type::Option(Box::new(str_ref_ty.clone()));
    let layout = context.layout(&option_ty)?;
    let encoded = match value {
        Some(slice) => {
            let item_layout = context.layout(&str_ref_ty)?;
            let item = context.encode_owned(slice, item_layout)?;
            DynamicValue::some(layout, item)?
        }
        None => DynamicValue::none(layout)?,
    };
    context.publish(encoded)
}

pub fn len<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::len expects 1 argument".to_owned().into());
    };
    let len = context.read(receiver, |read| with_text(&read, str::len))?;
    publish_usize(context, len)
}

pub fn is_empty<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::is_empty expects 1 argument".to_owned().into());
    };
    let empty = context.read(receiver, |read| with_text(&read, str::is_empty))?;
    publish_bool(context, empty)
}

pub fn contains<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::contains expects 2 arguments".to_owned().into());
    };
    let matched = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| with_text(&pat, |pat| text.contains(pat)))?
    })?;
    publish_bool(context, matched)
}

pub fn starts_with<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, prefix] = arguments else {
        return Err("str::starts_with expects 2 arguments".to_owned().into());
    };
    let matched = context.read_pair(receiver, prefix, |recv, pat| {
        with_text(&recv, |text| with_text(&pat, |pat| text.starts_with(pat)))?
    })?;
    publish_bool(context, matched)
}

pub fn ends_with<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, suffix] = arguments else {
        return Err("str::ends_with expects 2 arguments".to_owned().into());
    };
    let matched = context.read_pair(receiver, suffix, |recv, pat| {
        with_text(&recv, |text| with_text(&pat, |pat| text.ends_with(pat)))?
    })?;
    publish_bool(context, matched)
}

pub fn find<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::find expects 2 arguments".to_owned().into());
    };
    let found = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| with_text(&pat, |pat| text.find(pat)))?
    })?;
    publish_option_usize(context, found)
}

pub fn rfind<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::rfind expects 2 arguments".to_owned().into());
    };
    let found = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| with_text(&pat, |pat| text.rfind(pat)))?
    })?;
    publish_option_usize(context, found)
}

fn subslice_range(parent: &str, child: &str) -> (usize, usize) {
    let start = child.as_ptr() as usize - parent.as_ptr() as usize;
    (start, start + child.len())
}

pub fn trim<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::trim expects 1 argument".to_owned().into());
    };
    let (start, end) = context.read(receiver, |read| {
        with_text(&read, |text| subslice_range(text, text.trim()))
    })?;
    context.slice_str(receiver, start, end)
}

pub fn trim_start<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::trim_start expects 1 argument".to_owned().into());
    };
    let (start, end) = context.read(receiver, |read| {
        with_text(&read, |text| subslice_range(text, text.trim_start()))
    })?;
    context.slice_str(receiver, start, end)
}

pub fn trim_end<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::trim_end expects 1 argument".to_owned().into());
    };
    let (start, end) = context.read(receiver, |read| {
        with_text(&read, |text| subslice_range(text, text.trim_end()))
    })?;
    context.slice_str(receiver, start, end)
}

pub fn strip_prefix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, prefix] = arguments else {
        return Err("str::strip_prefix expects 2 arguments".to_owned().into());
    };
    let range = context.read_pair(receiver, prefix, |recv, pat| {
        with_text(&recv, |text| {
            with_text(&pat, |pat| {
                text.strip_prefix(pat)
                    .map(|rest| subslice_range(text, rest))
            })
        })?
    })?;
    let slice = match range {
        Some((start, end)) => Some(context.slice_str(receiver, start, end)?),
        None => None,
    };
    publish_option_str(context, slice)
}

pub fn strip_suffix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, suffix] = arguments else {
        return Err("str::strip_suffix expects 2 arguments".to_owned().into());
    };
    let range = context.read_pair(receiver, suffix, |recv, pat| {
        with_text(&recv, |text| {
            with_text(&pat, |pat| {
                text.strip_suffix(pat)
                    .map(|rest| subslice_range(text, rest))
            })
        })?
    })?;
    let slice = match range {
        Some((start, end)) => Some(context.slice_str(receiver, start, end)?),
        None => None,
    };
    publish_option_str(context, slice)
}

pub fn split_once<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, delimiter] = arguments else {
        return Err("str::split_once expects 2 arguments".to_owned().into());
    };
    let parts = context.read_pair(receiver, delimiter, |recv, delim| {
        with_text(&recv, |text| {
            with_text(&delim, |delim| {
                text.split_once(delim)
                    .map(|(left, right)| (subslice_range(text, left), subslice_range(text, right)))
            })
        })?
    })?;
    let str_ref_ty = Type::str_ref();
    let tuple_ty = Type::Tuple(vec![str_ref_ty.clone(), str_ref_ty.clone()]);
    let option_ty = Type::Option(Box::new(tuple_ty.clone()));
    let option_layout = context.layout(&option_ty)?;
    let encoded = match parts {
        Some(((l_start, l_end), (r_start, r_end))) => {
            let left = context.slice_str(receiver, l_start, l_end)?;
            let right = context.slice_str(receiver, r_start, r_end)?;
            let item_layout = context.layout(&str_ref_ty)?;
            let tuple_layout = context.layout(&tuple_ty)?;
            let left = context.encode_owned(left, item_layout.clone())?;
            let right = context.encode_owned(right, item_layout)?;
            let tuple = DynamicValue::record(tuple_layout, vec![left, right])?;
            DynamicValue::some(option_layout, tuple)?
        }
        None => DynamicValue::none(option_layout)?,
    };
    context.publish(encoded)
}

pub fn split<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::split expects 2 arguments".to_owned().into());
    };
    let ranges = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| {
            with_text(&pat, |pat| {
                text.split(pat)
                    .map(|part| subslice_range(text, part))
                    .collect::<Vec<_>>()
            })
        })?
    })?;
    let str_ref_ty = Type::str_ref();
    let item_layout = context.layout(&str_ref_ty)?;
    let mut items = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let slice = context.slice_str(receiver, start, end)?;
        items.push(context.encode_owned(slice, item_layout.clone())?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![str_ref_ty],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn lines<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::lines expects 1 argument".to_owned().into());
    };
    let ranges = context.read(receiver, |recv| {
        with_text(&recv, |text| {
            text.lines()
                .map(|line| subslice_range(text, line))
                .collect::<Vec<_>>()
        })
    })?;
    let str_ref_ty = Type::str_ref();
    let item_layout = context.layout(&str_ref_ty)?;
    let mut items = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let slice = context.slice_str(receiver, start, end)?;
        items.push(context.encode_owned(slice, item_layout.clone())?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![str_ref_ty],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn chars<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::chars expects 1 argument".to_owned().into());
    };
    let item_layout = DynamicLayout::copy_of::<char>(Type::Char);
    let items = context.read(receiver, |recv| {
        with_text(&recv, |text| {
            text.chars()
                .map(|ch| DynamicValue::from_rust(item_layout.clone(), ch))
                .collect::<Result<Vec<_>, _>>()
        })?
    })?;
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![Type::Char],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn bytes<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::bytes expects 1 argument".to_owned().into());
    };
    let item_layout = DynamicLayout::copy_of::<u8>(Type::Integer(rils_syntax::IntegerType::U8));
    let items = context.read(receiver, |recv| {
        with_text(&recv, |text| {
            text.bytes()
                .map(|byte| DynamicValue::from_rust(item_layout.clone(), byte))
                .collect::<Result<Vec<_>, _>>()
        })?
    })?;
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![Type::Integer(rils_syntax::IntegerType::U8)],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn replace<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, from, to] = arguments else {
        return Err("str::replace expects 3 arguments".to_owned().into());
    };
    let from_text = context.read(from, |read| with_text(&read, str::to_owned))?;
    let result = context.read_pair(receiver, to, |recv, to_read| {
        with_text(&recv, |text| {
            with_text(&to_read, |to_str| text.replace(&from_text, to_str))
        })?
    })?;
    publish_string(context, result)
}

pub fn to_lowercase<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::to_lowercase expects 1 argument".to_owned().into());
    };
    let lowered = context.read(receiver, |read| with_text(&read, str::to_lowercase))?;
    publish_string(context, lowered)
}

pub fn to_uppercase<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::to_uppercase expects 1 argument".to_owned().into());
    };
    let uppered = context.read(receiver, |read| with_text(&read, str::to_uppercase))?;
    publish_string(context, uppered)
}

pub fn repeat<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, count] = arguments else {
        return Err("str::repeat expects 2 arguments".to_owned().into());
    };
    let count = context.read(count, |read| {
        read.with_rust::<usize, _>(|n| *n)
            .or_else(|_| read.with_rust::<super::super::integer::Number<usize>, _>(|n| n.0))
    })?;
    let repeated = context.read(receiver, |read| with_text(&read, |text| text.repeat(count)))?;
    publish_string(context, repeated)
}

pub fn to_string<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::to_string expects 1 argument".to_owned().into());
    };
    let owned = context.read(receiver, |read| with_text(&read, str::to_owned))?;
    publish_string(context, owned)
}

pub fn get<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, range] = arguments else {
        return Err("str::get expects 2 arguments".to_owned().into());
    };
    let (start, end) = context.read(range, |read| {
        read.with_rust::<Range<usize>, _>(Range::bounds)
    })?;
    let valid = context.read(receiver, |read| {
        with_text(&read, |text| text.get(start..end).is_some())
    })?;
    let slice = if valid {
        Some(context.slice_str(receiver, start, end)?)
    } else {
        None
    };
    publish_option_str(context, slice)
}

fn read_usize<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<usize, C::Error> {
    context.read(value, |read| {
        read.with_rust::<usize, _>(|n| *n)
            .or_else(|_| read.with_rust::<super::super::integer::Number<usize>, _>(|n| n.0))
    })
}

pub fn as_bytes<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::as_bytes expects 1 argument".to_owned().into());
    };
    context.slice_bytes(receiver)
}

pub fn rsplit_once<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, delimiter] = arguments else {
        return Err("str::rsplit_once expects 2 arguments".to_owned().into());
    };
    let parts = context.read_pair(receiver, delimiter, |recv, delim| {
        with_text(&recv, |text| {
            with_text(&delim, |delim| {
                text.rsplit_once(delim)
                    .map(|(left, right)| (subslice_range(text, left), subslice_range(text, right)))
            })
        })?
    })?;
    let str_ref_ty = Type::str_ref();
    let tuple_ty = Type::Tuple(vec![str_ref_ty.clone(), str_ref_ty.clone()]);
    let option_ty = Type::Option(Box::new(tuple_ty.clone()));
    let option_layout = context.layout(&option_ty)?;
    let encoded = match parts {
        Some(((l_start, l_end), (r_start, r_end))) => {
            let left = context.slice_str(receiver, l_start, l_end)?;
            let right = context.slice_str(receiver, r_start, r_end)?;
            let item_layout = context.layout(&str_ref_ty)?;
            let tuple_layout = context.layout(&tuple_ty)?;
            let left = context.encode_owned(left, item_layout.clone())?;
            let right = context.encode_owned(right, item_layout)?;
            let tuple = DynamicValue::record(tuple_layout, vec![left, right])?;
            DynamicValue::some(option_layout, tuple)?
        }
        None => DynamicValue::none(option_layout)?,
    };
    context.publish(encoded)
}

pub fn rsplit<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::rsplit expects 2 arguments".to_owned().into());
    };
    let ranges = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| {
            with_text(&pat, |pat| {
                text.rsplit(pat)
                    .map(|part| subslice_range(text, part))
                    .collect::<Vec<_>>()
            })
        })?
    })?;
    let str_ref_ty = Type::str_ref();
    let item_layout = context.layout(&str_ref_ty)?;
    let mut items = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let slice = context.slice_str(receiver, start, end)?;
        items.push(context.encode_owned(slice, item_layout.clone())?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![str_ref_ty],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn split_whitespace<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::split_whitespace expects 1 argument".to_owned().into());
    };
    let ranges = context.read(receiver, |recv| {
        with_text(&recv, |text| {
            text.split_whitespace()
                .map(|part| subslice_range(text, part))
                .collect::<Vec<_>>()
        })
    })?;
    let str_ref_ty = Type::str_ref();
    let item_layout = context.layout(&str_ref_ty)?;
    let mut items = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let slice = context.slice_str(receiver, start, end)?;
        items.push(context.encode_owned(slice, item_layout.clone())?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![str_ref_ty],
    };
    context.publish_owned_iterator(iter_ty, item_layout, items)
}

pub fn char_indices<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("str::char_indices expects 1 argument".to_owned().into());
    };
    let pairs = context.read(receiver, |recv| {
        with_text(&recv, |text| text.char_indices().collect::<Vec<_>>())
    })?;
    let tuple_ty = Type::Tuple(vec![Type::USIZE, Type::Char]);
    let tuple_layout = context.layout(&tuple_ty)?;
    let usize_layout = DynamicLayout::copy_of::<usize>(Type::USIZE);
    let char_layout = DynamicLayout::copy_of::<char>(Type::Char);
    let mut items = Vec::with_capacity(pairs.len());
    for (index, ch) in pairs {
        let idx_val = DynamicValue::from_rust(usize_layout.clone(), index)?;
        let ch_val = DynamicValue::from_rust(char_layout.clone(), ch)?;
        items.push(DynamicValue::record(
            tuple_layout.clone(),
            vec![idx_val, ch_val],
        )?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![tuple_ty],
    };
    context.publish_owned_iterator(iter_ty, tuple_layout, items)
}

pub fn match_indices<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, pattern] = arguments else {
        return Err("str::match_indices expects 2 arguments".to_owned().into());
    };
    let matches = context.read_pair(receiver, pattern, |recv, pat| {
        with_text(&recv, |text| {
            with_text(&pat, |pat| {
                text.match_indices(pat)
                    .map(|(index, part)| (index, subslice_range(text, part)))
                    .collect::<Vec<_>>()
            })
        })?
    })?;
    let str_ref_ty = Type::str_ref();
    let tuple_ty = Type::Tuple(vec![Type::USIZE, str_ref_ty.clone()]);
    let tuple_layout = context.layout(&tuple_ty)?;
    let usize_layout = DynamicLayout::copy_of::<usize>(Type::USIZE);
    let str_layout = context.layout(&str_ref_ty)?;
    let mut items = Vec::with_capacity(matches.len());
    for (index, (start, end)) in matches {
        let idx_val = DynamicValue::from_rust(usize_layout.clone(), index)?;
        let slice = context.slice_str(receiver, start, end)?;
        let str_val = context.encode_owned(slice, str_layout.clone())?;
        items.push(DynamicValue::record(
            tuple_layout.clone(),
            vec![idx_val, str_val],
        )?);
    }
    let iter_ty = Type::Named {
        name: "Iter".into(),
        arguments: vec![tuple_ty],
    };
    context.publish_owned_iterator(iter_ty, tuple_layout, items)
}

pub fn is_char_boundary<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, index] = arguments else {
        return Err("str::is_char_boundary expects 2 arguments"
            .to_owned()
            .into());
    };
    let index = read_usize(context, index)?;
    let boundary = context.read(receiver, |read| {
        with_text(&read, |text| text.is_char_boundary(index))
    })?;
    publish_bool(context, boundary)
}

pub fn floor_char_boundary<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, index] = arguments else {
        return Err("str::floor_char_boundary expects 2 arguments"
            .to_owned()
            .into());
    };
    let index = read_usize(context, index)?;
    let boundary = context.read(receiver, |read| {
        with_text(&read, |text| super::floor_char_boundary(text, index))
    })?;
    publish_usize(context, boundary)
}

pub fn ceil_char_boundary<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, index] = arguments else {
        return Err("str::ceil_char_boundary expects 2 arguments"
            .to_owned()
            .into());
    };
    let index = read_usize(context, index)?;
    let boundary = context.read(receiver, |read| {
        with_text(&read, |text| super::ceil_char_boundary(text, index))
    })?;
    publish_usize(context, boundary)
}
