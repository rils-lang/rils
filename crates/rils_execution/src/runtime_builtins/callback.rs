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
