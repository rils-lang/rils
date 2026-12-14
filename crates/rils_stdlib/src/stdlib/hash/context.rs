//! Checked access to a hash state and its typed input operations.
use std::{cell::Cell, hash::Hasher};

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::DefaultHasher;

mod write;
pub use write::{
    finish, write, write_i8, write_i16, write_i32, write_i64, write_i128, write_isize,
    write_length_prefix, write_str, write_u8, write_u16, write_u32, write_u64, write_u128,
    write_usize,
};

enum HashEvent {
    Bytes(Vec<u8>),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    Usize(usize),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    Isize(isize),
    Str(String),
}

#[derive(Default)]
struct RecordedHash {
    events: Vec<HashEvent>,
    inspected: Cell<bool>,
}

impl Hasher for RecordedHash {
    fn finish(&self) -> u64 {
        self.inspected.set(true);
        0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.events.push(HashEvent::Bytes(bytes.to_vec()));
    }
    fn write_u8(&mut self, i: u8) {
        self.events.push(HashEvent::U8(i));
    }
    fn write_u16(&mut self, i: u16) {
        self.events.push(HashEvent::U16(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.events.push(HashEvent::U32(i));
    }
    fn write_u64(&mut self, i: u64) {
        self.events.push(HashEvent::U64(i));
    }
    fn write_u128(&mut self, i: u128) {
        self.events.push(HashEvent::U128(i));
    }
    fn write_usize(&mut self, i: usize) {
        self.events.push(HashEvent::Usize(i));
    }
    fn write_i8(&mut self, i: i8) {
        self.events.push(HashEvent::I8(i));
    }
    fn write_i16(&mut self, i: i16) {
        self.events.push(HashEvent::I16(i));
    }
    fn write_i32(&mut self, i: i32) {
        self.events.push(HashEvent::I32(i));
    }
    fn write_i64(&mut self, i: i64) {
        self.events.push(HashEvent::I64(i));
    }
    fn write_i128(&mut self, i: i128) {
        self.events.push(HashEvent::I128(i));
    }
    fn write_isize(&mut self, i: isize) {
        self.events.push(HashEvent::Isize(i));
    }
}

impl RecordedHash {
    fn into_events(self) -> Result<Vec<HashEvent>, String> {
        if self.inspected.get() {
            return Err(
                "native Hash implementations cannot inspect a callback hasher state yet".into(),
            );
        }
        Ok(self.events)
    }
}

enum PrefixKind {
    Tag(usize),
    Length(usize),
}

enum HashPlan {
    Leaf(Vec<HashEvent>),
    Children {
        prefix: Option<PrefixKind>,
        children: Vec<DynamicPathStep>,
    },
}

fn replay_event<C: NativeCallContext>(
    context: &mut C,
    state: &C::Value,
    event: &HashEvent,
) -> Result<(), C::Error> {
    match event {
        HashEvent::Bytes(bytes) => write::write_bytes(context, state, bytes),
        HashEvent::U8(v) => write::dispatch_write_u8(context, state, *v),
        HashEvent::U16(v) => write::dispatch_write_u16(context, state, *v),
        HashEvent::U32(v) => write::dispatch_write_u32(context, state, *v),
        HashEvent::U64(v) => write::dispatch_write_u64(context, state, *v),
        HashEvent::U128(v) => write::dispatch_write_u128(context, state, *v),
        HashEvent::Usize(v) => write::dispatch_write_usize(context, state, *v),
        HashEvent::I8(v) => write::dispatch_write_i8(context, state, *v),
        HashEvent::I16(v) => write::dispatch_write_i16(context, state, *v),
        HashEvent::I32(v) => write::dispatch_write_i32(context, state, *v),
        HashEvent::I64(v) => write::dispatch_write_i64(context, state, *v),
        HashEvent::I128(v) => write::dispatch_write_i128(context, state, *v),
        HashEvent::Isize(v) => write::dispatch_write_isize(context, state, *v),
        HashEvent::Str(text) => write::dispatch_write_str(context, state, text),
    }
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
    let plan = context.read(value, |read| {
        if let Ok(text) = crate::stdlib::str_slice::context::with_text(&read, str::to_owned) {
            return Ok(HashPlan::Leaf(vec![HashEvent::Str(text)]));
        }
        match read {
            NativeRead::Leaf(leaf) => {
                let mut recorded = RecordedHash::default();
                crate::native::registry().hash_leaf(&leaf, &mut recorded)?;
                Ok(HashPlan::Leaf(recorded.into_events()?))
            }
            NativeRead::View(view) => {
                let layout = view.layout()?;
                if layout.is_rust_value() {
                    let leaf = view.leaf()?;
                    let mut recorded = RecordedHash::default();
                    crate::native::registry().hash_leaf(&leaf, &mut recorded)?;
                    return Ok(HashPlan::Leaf(recorded.into_events()?));
                }
                if layout.option_item().is_some() {
                    let present = view.option_is_some()?;
                    return Ok(HashPlan::Children {
                        prefix: Some(PrefixKind::Tag(usize::from(present))),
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
                        prefix: Some(PrefixKind::Tag(index)),
                        children: vec![DynamicPathStep::Variant(index)],
                    });
                }
                if layout.is_variant()
                    && crate::native::registry().hashes_variant(layout.rils_type())
                {
                    let index = view.variant_index()?;
                    let is_unit = layout.variant_alternatives().is_some_and(|items| {
                        items
                            .get(index)
                            .is_some_and(|item| matches!(item.rils_type(), Type::Unit))
                    });
                    return Ok(HashPlan::Children {
                        prefix: Some(PrefixKind::Tag(index)),
                        children: if is_unit {
                            Vec::new()
                        } else {
                            vec![DynamicPathStep::Variant(index)]
                        },
                    });
                }
                if matches!(layout.rils_type(), Type::Array { .. } | Type::Tuple(_))
                    && let Some(count) = layout.field_count()
                {
                    let prefix = matches!(layout.rils_type(), Type::Array { .. })
                        .then_some(PrefixKind::Length(count));
                    return Ok(HashPlan::Children {
                        prefix,
                        children: (0..count).map(DynamicPathStep::Field).collect(),
                    });
                }
                if layout.is_sequence() {
                    let len = view.sequence_len()?;
                    return Ok(HashPlan::Children {
                        prefix: Some(PrefixKind::Length(len)),
                        children: (0..len).map(DynamicPathStep::Index).collect(),
                    });
                }
                Err(format!(
                    "{} has no registered native hash",
                    layout.rils_type()
                ))
            }
            NativeRead::Str(text) => Ok(HashPlan::Leaf(vec![HashEvent::Str(text.to_owned())])),
            NativeRead::Host(ty) => Err(format!("{ty} has no registered native hash")),
        }
    })?;
    match plan {
        HashPlan::Leaf(events) => {
            for event in &events {
                replay_event(context, state, event)?;
            }
        }
        HashPlan::Children { prefix, children } => {
            match prefix {
                Some(PrefixKind::Tag(tag)) => write::dispatch_write_usize(context, state, tag)?,
                Some(PrefixKind::Length(len)) => {
                    write::dispatch_write_length_prefix(context, state, len)?;
                }
                None => {}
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

fn expect_unit<C: NativeCallContext>(context: &C, value: &C::Value) -> Result<(), C::Error> {
    context.read(value, |read| read.with_rust::<(), _>(|_| ()))
}
