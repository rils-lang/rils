//! Typed `core::hash::Hasher` write handlers and default-chain dispatchers.
//!
//! Built-in `DefaultHasher` executes directly on `std::collections::hash_map::DefaultHasher`
//! with zero intermediate buffers. User `Hasher` implementations follow the exact Rust
//! `core::hash::Hasher` default delegation chain:
//! - `write_u{8,16,32,64,128,size}` -> `Hasher::write(&i.to_ne_bytes())`
//! - `write_i{8,16,32,64,128,size}` -> `Hasher::write_u*(i as u*)`
//! - `write_length_prefix(len)` -> `Hasher::write_usize(len)`
//! - `write_str(s)` -> `Hasher::write(s.as_bytes()); Hasher::write_u8(0xff)`

use std::hash::Hasher;

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::{IntegerType, Type};
use rils_value::{DynamicLayout, DynamicValue};

use super::super::DefaultHasher;

fn expect_unit<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<(), C::Error> {
    context.read(value, |read| read.with_rust::<(), _>(|_| ()))
}

fn publish_unit<C: NativeCallContext>(context: &C) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn is_default_hasher<C: NativeCallContext>(
    context: &C,
    state: &C::Value,
) -> Result<bool, C::Error> {
    context.read(state, |read| {
        Ok(read.with_rust::<DefaultHasher, _>(|_| ()).is_ok())
    })
}

fn read_int<T: Copy + 'static, C: NativeCallContext>(
    context: &C,
    value: &C::Value,
    method: &str,
) -> Result<T, C::Error> {
    context.read(value, |read| {
        read.with_rust::<T, _>(|value| *value)
            .or_else(|_| {
                read.with_rust::<crate::stdlib::integer::Number<T>, _>(|value| *value.as_ref())
            })
            .map_err(|_| format!("Hasher::{method} expects an integer argument"))
    })
}

fn publish_int<T: Copy + 'static, C: NativeCallContext>(
    context: &C,
    ty: IntegerType,
    value: T,
) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<T>(Type::Integer(ty)),
        value,
    )?)
}

pub(super) fn write_bytes<C: NativeCallContext>(
    context: &mut C,
    state: &C::Value,
    bytes: &[u8],
) -> Result<(), C::Error> {
    if is_default_hasher(context, state)? {
        context.with_mut::<DefaultHasher, _>(state, |state| state.write(bytes))?;
        return Ok(());
    }
    let byte = DynamicLayout::copy_of::<u8>(Type::Integer(IntegerType::U8));
    let array = DynamicLayout::array(byte.clone(), bytes.len())?;
    let values = bytes
        .iter()
        .map(|value| DynamicValue::from_rust(byte.clone(), *value))
        .collect::<Result<Vec<_>, _>>()?;
    let array = context.publish(DynamicValue::record(array, values)?)?;
    let array = context.reference(array, false)?;
    let result = context
        .invoke_trait(
            state,
            &Type::named("core::hash::Hasher"),
            "write",
            vec![array],
        )?
        .ok_or_else(|| C::Error::from("Hasher::write is not implemented".to_owned()))?;
    expect_unit(context, &result)?;
    Ok(())
}

macro_rules! unsigned_write_ops {
    ($(($fn_name:ident, $dispatch_name:ident, $ty:ty, $int_ty:expr)),* $(,)?) => {
        $(
            /// Invokes a user override of `Hasher::$fn_name` if present, otherwise falls back
            /// to `Hasher::write(&value.to_ne_bytes())`.
            pub(super) fn $dispatch_name<C: NativeCallContext>(
                context: &mut C,
                state: &C::Value,
                value: $ty,
            ) -> Result<(), C::Error> {
                if is_default_hasher(context, state)? {
                    context.with_mut::<DefaultHasher, _>(state, |state| state.$fn_name(value))?;
                    return Ok(());
                }
                let argument = publish_int(context, $int_ty, value)?;
                if let Some(result) = context.invoke_trait(
                    state,
                    &Type::named("core::hash::Hasher"),
                    stringify!($fn_name),
                    vec![argument],
                )? {
                    return expect_unit(context, &result);
                }
                write_bytes(context, state, &value.to_ne_bytes())
            }

            /// Default context handler for `core::hash::Hasher::$fn_name`.
            pub fn $fn_name<C: NativeCallContext>(
                context: &mut C,
                arguments: &[C::Value],
            ) -> Result<C::Value, C::Error> {
                let [state, value] = arguments else {
                    return Err(
                        concat!("Hasher::", stringify!($fn_name), " expects two arguments")
                            .to_owned()
                            .into(),
                    );
                };
                let _ = context.mutable_reference(state)?;
                let value = read_int::<$ty, _>(context, value, stringify!($fn_name))?;
                if is_default_hasher(context, state)? {
                    context.with_mut::<DefaultHasher, _>(state, |state| state.$fn_name(value))?;
                } else {
                    write_bytes(context, state, &value.to_ne_bytes())?;
                }
                publish_unit(context)
            }
        )*
    };
}

macro_rules! signed_write_ops {
    ($(($fn_name:ident, $dispatch_name:ident, $ty:ty, $int_ty:expr, $unsigned_ty:ty, $unsigned_dispatch:ident)),* $(,)?) => {
        $(
            /// Invokes a user override of `Hasher::$fn_name` if present, otherwise delegates
            /// to `Hasher::write_u*` with two's-complement bit reinterpretation.
            pub(super) fn $dispatch_name<C: NativeCallContext>(
                context: &mut C,
                state: &C::Value,
                value: $ty,
            ) -> Result<(), C::Error> {
                if is_default_hasher(context, state)? {
                    context.with_mut::<DefaultHasher, _>(state, |state| state.$fn_name(value))?;
                    return Ok(());
                }
                let argument = publish_int(context, $int_ty, value)?;
                if let Some(result) = context.invoke_trait(
                    state,
                    &Type::named("core::hash::Hasher"),
                    stringify!($fn_name),
                    vec![argument],
                )? {
                    return expect_unit(context, &result);
                }
                $unsigned_dispatch(context, state, value as $unsigned_ty)
            }

            /// Default context handler for `core::hash::Hasher::$fn_name`.
            pub fn $fn_name<C: NativeCallContext>(
                context: &mut C,
                arguments: &[C::Value],
            ) -> Result<C::Value, C::Error> {
                let [state, value] = arguments else {
                    return Err(
                        concat!("Hasher::", stringify!($fn_name), " expects two arguments")
                            .to_owned()
                            .into(),
                    );
                };
                let _ = context.mutable_reference(state)?;
                let value = read_int::<$ty, _>(context, value, stringify!($fn_name))?;
                if is_default_hasher(context, state)? {
                    context.with_mut::<DefaultHasher, _>(state, |state| state.$fn_name(value))?;
                } else {
                    $unsigned_dispatch(context, state, value as $unsigned_ty)?;
                }
                publish_unit(context)
            }
        )*
    };
}

unsigned_write_ops!(
    (write_u8, dispatch_write_u8, u8, IntegerType::U8),
    (write_u16, dispatch_write_u16, u16, IntegerType::U16),
    (write_u32, dispatch_write_u32, u32, IntegerType::U32),
    (write_u64, dispatch_write_u64, u64, IntegerType::U64),
    (write_u128, dispatch_write_u128, u128, IntegerType::U128),
    (write_usize, dispatch_write_usize, usize, IntegerType::Usize),
);

signed_write_ops!(
    (
        write_i8,
        dispatch_write_i8,
        i8,
        IntegerType::I8,
        u8,
        dispatch_write_u8
    ),
    (
        write_i16,
        dispatch_write_i16,
        i16,
        IntegerType::I16,
        u16,
        dispatch_write_u16
    ),
    (
        write_i32,
        dispatch_write_i32,
        i32,
        IntegerType::I32,
        u32,
        dispatch_write_u32
    ),
    (
        write_i64,
        dispatch_write_i64,
        i64,
        IntegerType::I64,
        u64,
        dispatch_write_u64
    ),
    (
        write_i128,
        dispatch_write_i128,
        i128,
        IntegerType::I128,
        u128,
        dispatch_write_u128
    ),
    (
        write_isize,
        dispatch_write_isize,
        isize,
        IntegerType::Isize,
        usize,
        dispatch_write_usize
    ),
);

/// Invokes a user override of `Hasher::write_length_prefix` if present, otherwise delegates
/// to `Hasher::write_usize`.
pub(super) fn dispatch_write_length_prefix<C: NativeCallContext>(
    context: &mut C,
    state: &C::Value,
    len: usize,
) -> Result<(), C::Error> {
    if is_default_hasher(context, state)? {
        context.with_mut::<DefaultHasher, _>(state, |state| state.write_usize(len))?;
        return Ok(());
    }
    let argument = publish_int(context, IntegerType::Usize, len)?;
    if let Some(result) = context.invoke_trait(
        state,
        &Type::named("core::hash::Hasher"),
        "write_length_prefix",
        vec![argument],
    )? {
        return expect_unit(context, &result);
    }
    dispatch_write_usize(context, state, len)
}

/// Default context handler for `core::hash::Hasher::write_length_prefix`.
pub fn write_length_prefix<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [state, len] = arguments else {
        return Err("Hasher::write_length_prefix expects two arguments"
            .to_owned()
            .into());
    };
    let _ = context.mutable_reference(state)?;
    let len = read_int::<usize, _>(context, len, "write_length_prefix")?;
    if is_default_hasher(context, state)? {
        context.with_mut::<DefaultHasher, _>(state, |state| state.write_usize(len))?;
    } else {
        dispatch_write_usize(context, state, len)?;
    }
    publish_unit(context)
}

/// Invokes a user override of `Hasher::write_str` if present, otherwise delegates
/// to `Hasher::write(s.as_bytes())` followed by `Hasher::write_u8(0xff)`.
pub(super) fn dispatch_write_str<C: NativeCallContext>(
    context: &mut C,
    state: &C::Value,
    text: &str,
) -> Result<(), C::Error> {
    if is_default_hasher(context, state)? {
        context.with_mut::<DefaultHasher, _>(state, |state| {
            state.write(text.as_bytes());
            state.write_u8(0xff);
        })?;
        return Ok(());
    }
    let string_layout = context.layout(&Type::String)?;
    let owned = context.publish(DynamicValue::from_rust(
        string_layout,
        <crate::stdlib::string::String as From<std::string::String>>::from(text.to_owned()),
    )?)?;
    let owned_ref = context.reference(owned, false)?;
    let str_slice = context.slice_str(&owned_ref, 0, text.len())?;
    if let Some(result) = context.invoke_trait(
        state,
        &Type::named("core::hash::Hasher"),
        "write_str",
        vec![str_slice],
    )? {
        return expect_unit(context, &result);
    }
    write_bytes(context, state, text.as_bytes())?;
    dispatch_write_u8(context, state, 0xff)
}

/// Default context handler for `core::hash::Hasher::write_str`.
pub fn write_str<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [state, text] = arguments else {
        return Err("Hasher::write_str expects two arguments".to_owned().into());
    };
    let _ = context.mutable_reference(state)?;
    let text = context.read(text, |read| {
        crate::stdlib::str_slice::context::with_text(&read, str::to_owned)
            .map_err(|_| "Hasher::write_str expects `&str`".to_owned())
    })?;
    if is_default_hasher(context, state)? {
        context.with_mut::<DefaultHasher, _>(state, |state| {
            state.write(text.as_bytes());
            state.write_u8(0xff);
        })?;
    } else {
        write_bytes(context, state, text.as_bytes())?;
        dispatch_write_u8(context, state, 0xff)?;
    }
    publish_unit(context)
}

pub fn finish<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [state] = arguments else {
        return Err("Hasher::finish expects one argument".to_owned().into());
    };
    let hash = context.read(state, |read| {
        read.with_rust::<DefaultHasher, _>(Hasher::finish)
    })?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<u64>(Type::Integer(IntegerType::U64)),
        hash,
    )?)
}

pub fn write<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [state, bytes] = arguments else {
        return Err("Hasher::write expects two arguments".to_owned().into());
    };
    let window = context.slice_window(bytes)?;
    let bytes = context.read(bytes, |read| {
        let NativeRead::View(view) = read else {
            return Err("Hasher::write expects a byte slice".into());
        };
        let indexed = view.indexed()?;
        let (start, end) = window.unwrap_or((0, indexed.len()));
        (start..end)
            .map(|index| {
                let item = indexed.item(index)?;
                item.with_rust::<u8, _>(|value| *value).or_else(|_| {
                    item.with_rust::<crate::stdlib::integer::Number<u8>, _>(|value| *value.as_ref())
                })
            })
            .collect::<Result<Vec<_>, _>>()
    })?;
    context.with_mut::<DefaultHasher, _>(state, |state| state.write(&bytes))?;
    publish_unit(context)
}
