//! Attach concrete layouts to the results of standard-library constructor bodies.
use crate::{
    Type, Value, runtime_builtins::NativeOwnedContext, value::record_codec::NativeRecordCodec,
};
use rils_stdlib::storage::{EntrySchema, OwnedSequence};
use rils_value::DynamicValue;
use std::rc::Rc;

pub(crate) fn construct_empty(
    arguments: Vec<Value>,
    schema: &EntrySchema,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    call: impl FnOnce() -> OwnedSequence,
) -> Result<Value, String> {
    let owner = schema.owner;
    if !arguments.is_empty() {
        return Err(format!("{owner} constructor expects no arguments"));
    }
    let ty = expected.filter(|ty| ty.is_concrete_type()).ok_or_else(|| format!(
        "cannot infer the type arguments of `{owner}::new()`; add a type annotation or explicit type arguments"
    ))?;
    let layout = context.layout(ty)?;
    schema.validate(&layout)?;
    let payload = DynamicValue::sequence_from_elements(layout, call().into_elements())?;
    crate::value::native_instance::from_native(
        payload,
        Rc::new(NativeRecordCodec::with_definitions(
            &context.structs,
            &context.enums,
        )),
    )
}

pub(crate) fn construct_with_capacity(
    arguments: Vec<Value>,
    schema: &EntrySchema,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    call: impl FnOnce(usize) -> OwnedSequence,
) -> Result<Value, String> {
    let owner = schema.owner;
    if arguments.len() != 1 {
        return Err(format!(
            "{owner}::with_capacity expects 1 argument, found {}",
            arguments.len()
        ));
    }
    let capacity = arguments[0].get_cloned::<usize>()?;
    let ty = expected.filter(|ty| ty.is_concrete_type()).ok_or_else(|| format!(
        "cannot infer the type arguments of `{owner}::with_capacity(...)`; add a type annotation or explicit type arguments"
    ))?;
    let layout = context.layout(ty)?;
    schema.validate(&layout)?;
    let sequence = call(capacity);
    let initial_capacity = sequence.initial_capacity();
    let mut payload = DynamicValue::sequence_from_elements(layout, sequence.into_elements())?;
    if initial_capacity > 0 {
        payload
            .view_mut()
            .with_sequence_backend::<rils_stdlib::storage::Contiguous, _>(|storage| {
                storage.reserve_exact_initial(initial_capacity)
            })?;
    }
    crate::value::native_instance::from_native(
        payload,
        Rc::new(NativeRecordCodec::with_definitions(
            &context.structs,
            &context.enums,
        )),
    )
}
