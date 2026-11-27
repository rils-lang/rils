//! Scoped borrows shared by declaration-generated callback conversions.

use std::{cell::RefCell, rc::Rc};

use crate::{Value, environment::StorageSlot, value::ReferenceValue};

/// Retain a payload's native owner during a predicate call. This clones only
/// an identity handle (or a Copy leaf), never an owned payload.
pub(super) fn shared_argument(value: &Value) -> Value {
    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
    storage.borrow_mut().initialize(value.clone());
    Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, false)))
}
/// Check the declared invocation capability before entering native code, even
/// when that code takes a branch which never invokes the callback.
pub(super) fn check_arguments(
    symbol: &str,
    (signature, receiver): (rils_builtins::BuiltinSignature, usize),
    arguments: &[crate::Value],
) -> Result<(), String> {
    let arity = signature.parameters.len() + receiver;
    if arguments.len() != arity {
        return Err(format!(
            "native function `{symbol}` expects {arity} arguments, found {}",
            arguments.len()
        ));
    }
    for &(index, required) in signature.parameter_capabilities {
        let value = &arguments[index + receiver];
        let callable = value.callable().ok_or_else(|| {
            format!(
                "native callback argument {} of `{symbol}` requires a callable",
                index + 1
            )
        })?;
        if !callable.capability().satisfies(required) {
            return Err(format!(
                "native callback argument {} of `{symbol}` has incompatible capture capability: requires {}, found {}",
                index + 1,
                required.trait_name(),
                callable.capability().trait_name()
            ));
        }
    }
    Ok(())
}

pub(super) fn check_result(value: Value, expected: Option<&crate::Type>) -> Result<Value, String> {
    if let Some(expected) = expected
        && (!expected.is_concrete_type() || !expected.accepts(&value))
    {
        return Err(format!(
            "native callback result expects {expected}, found {}",
            value.type_name()
        ));
    }
    Ok(value)
}
