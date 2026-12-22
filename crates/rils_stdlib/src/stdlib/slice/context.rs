//! Context-backed subslicing for `core::slice::Slice` shared across execution backends.

use rils_native::NativeCallContext;

use crate::{stdlib::range::Range, storage::EntrySchema};

pub fn slice<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    subslice_impl(context, arguments, schema, false)
}

pub fn slice_mut<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    subslice_impl(context, arguments, schema, true)
}

fn subslice_impl<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    _schema: &EntrySchema,
    mutable: bool,
) -> Result<C::Value, C::Error> {
    let [receiver, range] = arguments.as_slice() else {
        return Err(String::from("slice indexing expects a receiver and a range").into());
    };
    let (start, end) = context.read(range, |read| {
        read.with_rust::<Range<usize>, _>(Range::bounds)
    })?;
    context.subslice(receiver, start, end, mutable)
}
