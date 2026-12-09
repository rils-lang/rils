//! Checked access to a hash state and its byte input.
use std::{
    cell::Cell,
    hash::{Hash, Hasher},
};

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::{IntegerType, Type};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::DefaultHasher;

#[derive(Default)]
struct Chunks {
    bytes: Vec<Vec<u8>>,
    inspected: Cell<bool>,
}
impl Hasher for Chunks {
    fn finish(&self) -> u64 {
        self.inspected.set(true);
        0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.bytes.push(bytes.to_vec());
    }
}

impl Chunks {
    fn into_bytes(self) -> Result<Vec<Vec<u8>>, String> {
        if self.inspected.get() {
            return Err(
                "native Hash implementations cannot inspect a callback hasher state yet".into(),
            );
        }
        Ok(self.bytes)
    }
}

enum HashPlan {
    Leaf(Vec<Vec<u8>>),
    Children {
        prefix: Option<usize>,
        children: Vec<DynamicPathStep>,
    },
}

/// Hash a standard-library native value through its registered Rust leaf implementation.
pub fn hash<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [value, state] = arguments else {
        return Err("Hash::hash expects two arguments".to_owned().into());
    };
    hash_value(context, value, state)?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}

fn hash_value<C: NativeCallContext>(
    context: &mut C,
    value: &C::Value,
    state: &C::Value,
) -> Result<(), C::Error> {
    let plan = context.read(value, |read| match read {
        NativeRead::Leaf(leaf) => {
            let mut chunks = Chunks::default();
            crate::native::registry().hash_leaf(&leaf, &mut chunks)?;
            Ok(HashPlan::Leaf(chunks.into_bytes()?))
        }
        NativeRead::View(view) => {
            let layout = view.layout()?;
            if layout.is_rust_value() {
                let mut chunks = Chunks::default();
                crate::native::registry().hash_leaf(&view.leaf()?, &mut chunks)?;
                return Ok(HashPlan::Leaf(chunks.into_bytes()?));
            }
            if layout.option_item().is_some() {
                let present = view.option_is_some()?;
                return Ok(HashPlan::Children {
                    prefix: Some(usize::from(present)),
                    children: if present {
                        vec![DynamicPathStep::Some]
                    } else {
                        Vec::new()
                    },
                });
            }
            if matches!(layout.rils_type(), Type::Result(_, _)) && layout.is_variant() {
                let index = view.variant_index()?;
                return Ok(HashPlan::Children {
                    prefix: Some(index),
                    children: vec![DynamicPathStep::Variant(index)],
                });
            }
            if matches!(layout.rils_type(), Type::Array { .. } | Type::Tuple(_))
                && let Some(count) = layout.field_count()
            {
                let prefix = matches!(layout.rils_type(), Type::Array { .. }).then_some(count);
                return Ok(HashPlan::Children {
                    prefix,
                    children: (0..count).map(DynamicPathStep::Field).collect(),
                });
            }
            if layout.is_sequence() {
                let len = view.sequence_len()?;
                return Ok(HashPlan::Children {
                    prefix: Some(len),
                    children: (0..len).map(DynamicPathStep::Index).collect(),
                });
            }
            Err(format!(
                "{} has no registered native hash",
                layout.rils_type()
            ))
        }
        NativeRead::Str(text) => {
            let mut chunks = Chunks::default();
            text.hash(&mut chunks);
            Ok(HashPlan::Leaf(chunks.into_bytes()?))
        }
        NativeRead::Host(ty) => Err(format!("{ty} has no registered native hash")),
    })?;
    match plan {
        HashPlan::Leaf(chunks) => {
            for bytes in chunks {
                write_bytes(context, state, &bytes)?;
            }
        }
        HashPlan::Children { prefix, children } => {
            if let Some(prefix) = prefix {
                let mut chunks = Chunks::default();
                prefix.hash(&mut chunks);
                for bytes in chunks.into_bytes()? {
                    write_bytes(context, state, &bytes)?;
                }
            }
            for step in children {
                let child = context.project(value, step)?;
                let state_argument = context.mutable_reference(state)?;
                if let Some(result) = context.invoke_trait(
                    &child,
                    &Type::named("core::hash::Hash"),
                    "hash",
                    vec![state_argument],
                )? {
                    expect_unit(context, &result)?;
                } else {
                    hash_value(context, &child, state)?;
                }
            }
        }
    }
    Ok(())
}

/// Compute a key's declared Hash implementation using the standard state.
pub fn digest<C: NativeCallContext>(context: &mut C, value: &C::Value) -> Result<u64, C::Error> {
    let layout = context.layout(&Type::named("DefaultHasher"))?;
    let state = context.publish(DynamicValue::from_rust(layout, DefaultHasher::new())?)?;
    let state = context.reference(state, true)?;
    let receiver = context.shared_reference(value)?;
    let argument = context.mutable_reference(&state)?;
    if let Some(result) = context.invoke_trait(
        &receiver,
        &Type::named("core::hash::Hash"),
        "hash",
        vec![argument],
    )? {
        expect_unit(context, &result)?;
    } else {
        hash_value(context, value, &state)?;
    }
    context.read(&state, |value| {
        value.with_rust::<DefaultHasher, _>(Hasher::finish)
    })
}

fn write_bytes<C: NativeCallContext>(
    context: &mut C,
    state: &C::Value,
    bytes: &[u8],
) -> Result<(), C::Error> {
    let standard = context.read(state, |read| {
        Ok(read.with_rust::<DefaultHasher, _>(|_| ()).is_ok())
    })?;
    if standard {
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

fn expect_unit<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<(), C::Error> {
    context.read(value, |read| read.with_rust::<(), _>(|_| ()))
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
    let bytes = context.read(bytes, |read| {
        let NativeRead::View(view) = read else {
            return Err("Hasher::write expects a byte slice".into());
        };
        let indexed = view.indexed()?;
        (0..indexed.len())
            .map(|index| {
                let item = indexed.item(index)?;
                item.with_rust::<u8, _>(|value| *value).or_else(|_| {
                    item.with_rust::<crate::stdlib::integer::Number<u8>, _>(|value| *value.as_ref())
                })
            })
            .collect::<Result<Vec<_>, _>>()
    })?;
    context.with_mut::<DefaultHasher, _>(state, |state| state.write(&bytes))?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(Type::Unit),
        (),
    )?)
}
