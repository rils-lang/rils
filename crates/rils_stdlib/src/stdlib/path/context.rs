//! Context-backed implementations of `core::path::PathBuf` methods and `std::path` helpers.

use rils_native::NativeCallContext;
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

use super::PathBuf;
use crate::stdlib::{str_slice::context::with_text, string::String as RilsString};

fn path_buf_type() -> Type {
    Type::named("PathBuf")
}

fn publish_unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn publish_bool<C: NativeCallContext>(context: &C, value: bool) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(Type::Bool),
        value,
    )?)
}

fn publish_char<C: NativeCallContext>(context: &C, value: char) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<char>(Type::Char),
        value,
    )?)
}

fn encode_string<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<DynamicValue, C::Error> {
    Ok(DynamicValue::from_rust(
        context.layout(&Type::String)?,
        <RilsString as From<std::string::String>>::from(value),
    )?)
}

fn publish_string<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<C::Value, C::Error> {
    context.publish(encode_string(context, value)?)
}

fn encode_path_buf<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<DynamicValue, C::Error> {
    Ok(DynamicValue::from_rust(
        context.layout(&path_buf_type())?,
        PathBuf::from_std_string(value),
    )?)
}

fn publish_path_buf<C: NativeCallContext>(
    context: &C,
    value: std::string::String,
) -> Result<C::Value, C::Error> {
    context.publish(encode_path_buf(context, value)?)
}

fn publish_option_path_buf<C: NativeCallContext>(
    context: &C,
    value: Option<std::string::String>,
) -> Result<C::Value, C::Error> {
    let layout = context.layout(&Type::Option(Box::new(path_buf_type())))?;
    let encoded = match value {
        Some(path) => DynamicValue::some(layout, encode_path_buf(context, path)?)?,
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

fn subslice_range(full: &str, sub: &str) -> Option<(usize, usize)> {
    let base = full.as_ptr() as usize;
    let ptr = sub.as_ptr() as usize;
    let start = ptr.checked_sub(base)?;
    let end = start.checked_add(sub.len())?;
    (end <= full.len()).then_some((start, end))
}

fn into_utf8_string(path: std::path::PathBuf, method: &str) -> Result<std::string::String, String> {
    path.into_os_string()
        .into_string()
        .map_err(|_| format!("{method} produced a non-UTF-8 path"))
}

fn read_path<C: NativeCallContext, R>(
    context: &C,
    value: &C::Value,
    method: &str,
    callback: impl FnOnce(&PathBuf) -> R,
) -> Result<R, C::Error> {
    context.read(value, |read| {
        read.with_rust::<PathBuf, _>(callback)
            .map_err(|_| format!("{method} expects a PathBuf receiver"))
    })
}

pub fn new<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("PathBuf::new expects 0 arguments".to_owned().into());
    }
    publish_path_buf(context, std::string::String::new())
}

pub fn as_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::as_str expects 1 argument".to_owned().into());
    };
    let len = read_path(context, receiver, "PathBuf::as_str", |path| {
        path.as_str_raw().len()
    })?;
    context.slice_str(receiver, 0, len)
}

pub fn into_string<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::into_string expects 1 argument".to_owned().into());
    };
    let text = read_path(context, receiver, "PathBuf::into_string", |path| {
        path.as_str_raw().to_owned()
    })?;
    publish_string(context, text)
}

pub fn is_empty<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::is_empty expects 1 argument".to_owned().into());
    };
    let empty = read_path(context, receiver, "PathBuf::is_empty", |path| {
        path.as_str_raw().is_empty()
    })?;
    publish_bool(context, empty)
}

pub fn push<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, path] = arguments else {
        return Err("PathBuf::push expects 2 arguments".to_owned().into());
    };
    let segment = context.read(path, |read| with_text(&read, str::to_owned))?;
    context.with_mut::<PathBuf, _>(receiver, |target| {
        let mut next = std::path::PathBuf::from(target.as_str_raw());
        next.push(&segment);
        let updated = into_utf8_string(next, "PathBuf::push")?;
        *target.inner_mut() = updated;
        Ok(())
    })??;
    publish_unit(context)
}

pub fn pop<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::pop expects 1 argument".to_owned().into());
    };
    let popped = context.with_mut::<PathBuf, _>(receiver, |target| {
        let mut next = std::path::PathBuf::from(target.as_str_raw());
        let popped = next.pop();
        if popped {
            let updated = into_utf8_string(next, "PathBuf::pop")?;
            *target.inner_mut() = updated;
        }
        Ok::<bool, String>(popped)
    })??;
    publish_bool(context, popped)
}

pub fn set_file_name<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, file_name] = arguments else {
        return Err("PathBuf::set_file_name expects 2 arguments"
            .to_owned()
            .into());
    };
    let name = context.read(file_name, |read| with_text(&read, str::to_owned))?;
    context.with_mut::<PathBuf, _>(receiver, |target| {
        let mut next = std::path::PathBuf::from(target.as_str_raw());
        next.set_file_name(&name);
        let updated = into_utf8_string(next, "PathBuf::set_file_name")?;
        *target.inner_mut() = updated;
        Ok(())
    })??;
    publish_unit(context)
}

pub fn set_extension<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, extension] = arguments else {
        return Err("PathBuf::set_extension expects 2 arguments"
            .to_owned()
            .into());
    };
    let ext = context.read(extension, |read| with_text(&read, str::to_owned))?;
    let updated = context.with_mut::<PathBuf, _>(receiver, |target| {
        let mut next = std::path::PathBuf::from(target.as_str_raw());
        let changed = next.set_extension(&ext);
        if changed {
            let text = into_utf8_string(next, "PathBuf::set_extension")?;
            *target.inner_mut() = text;
        }
        Ok::<bool, String>(changed)
    })??;
    publish_bool(context, updated)
}

pub fn clear<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::clear expects 1 argument".to_owned().into());
    };
    context.with_mut::<PathBuf, _>(receiver, |target| {
        target.inner_mut().clear();
    })?;
    publish_unit(context)
}

pub fn join<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, path] = arguments else {
        return Err("PathBuf::join expects 2 arguments".to_owned().into());
    };
    let joined = context.read_pair(receiver, path, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|base| {
            with_text(&rhs, |segment| {
                into_utf8_string(base.as_path().join(segment), "PathBuf::join")
            })
        })
        .map_err(|_| "PathBuf::join expects a PathBuf receiver".to_owned())??
    })?;
    publish_path_buf(context, joined)
}

pub fn with_file_name<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, file_name] = arguments else {
        return Err("PathBuf::with_file_name expects 2 arguments"
            .to_owned()
            .into());
    };
    let updated = context.read_pair(receiver, file_name, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|base| {
            with_text(&rhs, |name| {
                into_utf8_string(
                    base.as_path().with_file_name(name),
                    "PathBuf::with_file_name",
                )
            })
        })
        .map_err(|_| "PathBuf::with_file_name expects a PathBuf receiver".to_owned())??
    })?;
    publish_path_buf(context, updated)
}

pub fn with_extension<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, extension] = arguments else {
        return Err("PathBuf::with_extension expects 2 arguments"
            .to_owned()
            .into());
    };
    let updated = context.read_pair(receiver, extension, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|base| {
            with_text(&rhs, |ext| {
                into_utf8_string(
                    base.as_path().with_extension(ext),
                    "PathBuf::with_extension",
                )
            })
        })
        .map_err(|_| "PathBuf::with_extension expects a PathBuf receiver".to_owned())??
    })?;
    publish_path_buf(context, updated)
}

pub fn parent<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::parent expects 1 argument".to_owned().into());
    };
    let parent = read_path(context, receiver, "PathBuf::parent", |path| {
        path.as_path()
            .parent()
            .map(|p| {
                p.to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "PathBuf::parent produced a non-UTF-8 path".to_owned())
            })
            .transpose()
    })??;
    publish_option_path_buf(context, parent)
}

fn extract_str_component<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
    method: &str,
    extract: impl FnOnce(&std::path::Path) -> Option<&std::ffi::OsStr>,
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err(format!("{method} expects 1 argument").into());
    };
    let range = read_path(context, receiver, method, |path| {
        let full = path.as_str_raw();
        extract(path.as_path())
            .and_then(std::ffi::OsStr::to_str)
            .and_then(|sub| subslice_range(full, sub))
    })?;
    let slice = match range {
        Some((start, end)) => Some(context.slice_str(receiver, start, end)?),
        None => None,
    };
    publish_option_str(context, slice)
}

pub fn file_name<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    extract_str_component(context, arguments, "PathBuf::file_name", |path| {
        path.file_name()
    })
}

pub fn file_stem<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    extract_str_component(context, arguments, "PathBuf::file_stem", |path| {
        path.file_stem()
    })
}

pub fn extension<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    extract_str_component(context, arguments, "PathBuf::extension", |path| {
        path.extension()
    })
}

pub fn is_absolute<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::is_absolute expects 1 argument".to_owned().into());
    };
    let value = read_path(context, receiver, "PathBuf::is_absolute", |path| {
        path.as_path().is_absolute()
    })?;
    publish_bool(context, value)
}

pub fn is_relative<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::is_relative expects 1 argument".to_owned().into());
    };
    let value = read_path(context, receiver, "PathBuf::is_relative", |path| {
        path.as_path().is_relative()
    })?;
    publish_bool(context, value)
}

pub fn has_root<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::has_root expects 1 argument".to_owned().into());
    };
    let value = read_path(context, receiver, "PathBuf::has_root", |path| {
        path.as_path().has_root()
    })?;
    publish_bool(context, value)
}

pub fn starts_with<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, base] = arguments else {
        return Err("PathBuf::starts_with expects 2 arguments".to_owned().into());
    };
    let matched = context.read_pair(receiver, base, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|path| {
            with_text(&rhs, |prefix| path.as_path().starts_with(prefix))
        })
        .map_err(|_| "PathBuf::starts_with expects a PathBuf receiver".to_owned())?
    })?;
    publish_bool(context, matched)
}

pub fn ends_with<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, child] = arguments else {
        return Err("PathBuf::ends_with expects 2 arguments".to_owned().into());
    };
    let matched = context.read_pair(receiver, child, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|path| {
            with_text(&rhs, |suffix| path.as_path().ends_with(suffix))
        })
        .map_err(|_| "PathBuf::ends_with expects a PathBuf receiver".to_owned())?
    })?;
    publish_bool(context, matched)
}

pub fn strip_prefix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver, base] = arguments else {
        return Err("PathBuf::strip_prefix expects 2 arguments"
            .to_owned()
            .into());
    };
    let stripped = context.read_pair(receiver, base, |recv, rhs| {
        recv.with_rust::<PathBuf, _>(|path| {
            with_text(&rhs, |prefix| {
                path.as_path()
                    .strip_prefix(prefix)
                    .ok()
                    .and_then(std::path::Path::to_str)
                    .map(str::to_owned)
            })
        })
        .map_err(|_| "PathBuf::strip_prefix expects a PathBuf receiver".to_owned())?
    })?;
    publish_option_path_buf(context, stripped)
}

pub fn components<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::components expects 1 argument".to_owned().into());
    };
    let parts = read_path(context, receiver, "PathBuf::components", |path| {
        path.as_path()
            .components()
            .map(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "PathBuf::components encountered non-UTF-8 text".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()
    })??;
    let vec_ty = Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::String],
    };
    let vec_layout = context.layout(&vec_ty)?;
    let items = parts
        .into_iter()
        .map(|part| encode_string(context, part))
        .collect::<Result<Vec<_>, _>>()?;
    context.publish(DynamicValue::sequence(vec_layout, items)?)
}

pub fn ancestors<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [receiver] = arguments else {
        return Err("PathBuf::ancestors expects 1 argument".to_owned().into());
    };
    let paths = read_path(context, receiver, "PathBuf::ancestors", |path| {
        path.as_path()
            .ancestors()
            .map(|ancestor| {
                ancestor
                    .to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "PathBuf::ancestors encountered non-UTF-8 text".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()
    })??;
    let vec_ty = Type::Named {
        name: "Vec".into(),
        arguments: vec![path_buf_type()],
    };
    let vec_layout = context.layout(&vec_ty)?;
    let items = paths
        .into_iter()
        .map(|ancestor| encode_path_buf(context, ancestor))
        .collect::<Result<Vec<_>, _>>()?;
    context.publish(DynamicValue::sequence(vec_layout, items)?)
}

pub fn main_separator<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    if !arguments.is_empty() {
        return Err("std::path::main_separator expects 0 arguments"
            .to_owned()
            .into());
    }
    publish_char(context, std::path::MAIN_SEPARATOR)
}

pub fn is_separator<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [ch] = arguments else {
        return Err("std::path::is_separator expects 1 argument"
            .to_owned()
            .into());
    };
    let character = context.read(ch, |read| {
        read.with_rust::<char, _>(|c| *c)
            .map_err(|_| "std::path::is_separator expects a char argument".to_owned())
    })?;
    publish_bool(context, std::path::is_separator(character))
}
