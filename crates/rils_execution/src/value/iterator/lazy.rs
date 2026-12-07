//! Pull-based lazy iterator adapters (`take`, `skip`, `enumerate`, `map`, `filter`, `filter_map`).
use std::{cell::RefCell, rc::Rc};

use crate::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{NativeCallError, NativeCallbacks, NativeOwnedContext},
    types::IntegerType,
    value::{NativeObject, ReferenceValue, dynamic_option, native_usize},
};

use super::NativeCursor;

pub struct LazyAdapter {
    pub(crate) source: LazySource,
    pub(crate) kind: LazyKind,
}

pub enum LazySource {
    /// Another `NativeCursor` object (e.g. `Iter<T>`, `*IntoIter`, or a nested lazy adapter).
    CursorObject(NativeObject),
    /// A built-in non-cursor iterator such as `Range<T>`.
    Builtin(Value),
    /// A user-defined `struct` implementing `Iterator` (or a `BytecodeIteratorValue`).
    Script {
        storage: Rc<RefCell<StorageSlot>>,
        next_fn: Option<Value>,
    },
}

pub enum LazyKind {
    Take { remaining: usize },
    Skip { remaining: usize },
    Enumerate { index: usize },
    Map { func: Value },
    Filter { func: Value },
    FilterMap { func: Value },
}

impl LazyAdapter {
    pub fn new(source: LazySource, kind: LazyKind) -> Self {
        Self { source, kind }
    }

    pub(crate) fn next_value<E>(
        &mut self,
        output_item_type: &Type,
        declarations: &NativeOwnedContext,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Option<Value>, NativeCallError<E>> {
        match &mut self.kind {
            LazyKind::Take { remaining } => {
                if *remaining == 0 {
                    return Ok(None);
                }
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                *remaining -= 1;
                Ok(Some(item))
            }
            LazyKind::Skip { remaining } => {
                while *remaining > 0 {
                    if self.source.next_value(declarations, callbacks)?.is_none() {
                        *remaining = 0;
                        return Ok(None);
                    }
                    *remaining -= 1;
                }
                self.source.next_value(declarations, callbacks)
            }
            LazyKind::Enumerate { index } => {
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let current = *index;
                *index = index
                    .checked_add(1)
                    .ok_or_else(|| NativeCallError::Bridge("enumerate index overflow".into()))?;
                let tuple_ty = if matches!(output_item_type, Type::Tuple(fields) if fields.len() == 2)
                {
                    output_item_type.clone()
                } else {
                    let item_ty = Type::of_value(&item).ok_or_else(|| {
                        NativeCallError::Bridge("enumerate item has no concrete type".into())
                    })?;
                    Type::Tuple(vec![Type::Integer(IntegerType::Usize), item_ty])
                };
                let tuple = declarations
                    .storage()
                    .construct_tuple(&tuple_ty, vec![Value::from(native_usize(current)), item])
                    .map_err(NativeCallError::Bridge)?;
                Ok(Some(tuple))
            }
            LazyKind::Map { func } => {
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let mapped = callbacks
                    .invoke(func, vec![item])
                    .map_err(NativeCallError::Callback)?;
                Ok(Some(mapped))
            }
            LazyKind::Filter { func } => loop {
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
                slot.borrow_mut().initialize(item);
                let arg_ref = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                    slot.clone(),
                    false,
                )));
                let keep_val = callbacks
                    .invoke(func, vec![arg_ref])
                    .map_err(NativeCallError::Callback)?;
                let keep = keep_val.get_cloned::<bool>().map_err(|_| {
                    NativeCallError::Bridge("filter predicate must return bool".into())
                })?;
                if keep {
                    let item = slot.borrow_mut().take().map_err(|_| {
                        NativeCallError::Bridge("filter item is still borrowed or moved".into())
                    })?;
                    return Ok(Some(item));
                }
            },
            LazyKind::FilterMap { func } => loop {
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let mapped = callbacks
                    .invoke(func, vec![item])
                    .map_err(NativeCallError::Callback)?;
                let extracted = dynamic_option::take_owned_with_definitions(
                    mapped,
                    &declarations.structs,
                    &declarations.enums,
                )
                .map_err(NativeCallError::Bridge)?;
                if let Some(value) = extracted {
                    return Ok(Some(value));
                }
            },
        }
    }

    pub(crate) fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        match &self.source {
            LazySource::CursorObject(object) => visit(&Value::Native(object.clone())),
            LazySource::Builtin(value) => visit(value),
            LazySource::Script { storage, next_fn } => {
                if let Ok(value) = storage.borrow().read() {
                    visit(&value);
                }
                if let Some(func) = next_fn {
                    visit(func);
                }
            }
        }
        match &self.kind {
            LazyKind::Map { func } | LazyKind::Filter { func } | LazyKind::FilterMap { func } => {
                visit(func);
            }
            LazyKind::Take { .. } | LazyKind::Skip { .. } | LazyKind::Enumerate { .. } => {}
        }
    }

    pub(crate) fn has_active_references(&self) -> bool {
        let source_active = match &self.source {
            LazySource::CursorObject(object) => {
                Value::Native(object.clone()).has_active_references()
            }
            LazySource::Builtin(value) => value.has_active_references(),
            LazySource::Script { storage, next_fn } => {
                storage
                    .borrow()
                    .with_value(|value| Ok(value.has_active_references()))
                    .unwrap_or(false)
                    || next_fn.as_ref().is_some_and(Value::has_active_references)
            }
        };
        source_active
            || match &self.kind {
                LazyKind::Map { func }
                | LazyKind::Filter { func }
                | LazyKind::FilterMap { func } => func.has_active_references(),
                LazyKind::Take { .. } | LazyKind::Skip { .. } | LazyKind::Enumerate { .. } => false,
            }
    }

    pub(crate) fn is_partially_moved(&self) -> bool {
        let source_partial = match &self.source {
            LazySource::CursorObject(object) => Value::Native(object.clone()).is_partially_moved(),
            LazySource::Builtin(value) => value.is_partially_moved(),
            LazySource::Script { storage, next_fn } => {
                storage
                    .borrow()
                    .with_value(|value| Ok(value.is_partially_moved()))
                    .unwrap_or(false)
                    || next_fn.as_ref().is_some_and(Value::is_partially_moved)
            }
        };
        source_partial
            || match &self.kind {
                LazyKind::Map { func }
                | LazyKind::Filter { func }
                | LazyKind::FilterMap { func } => func.is_partially_moved(),
                LazyKind::Take { .. } | LazyKind::Skip { .. } | LazyKind::Enumerate { .. } => false,
            }
    }
}

impl LazySource {
    pub(crate) fn next_value<E>(
        &mut self,
        declarations: &NativeOwnedContext,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Option<Value>, NativeCallError<E>> {
        match self {
            Self::CursorObject(object) => {
                let mut result = None;
                object
                    .with_mut::<NativeCursor, _>(|cursor| {
                        result = Some(cursor.next_value_with_callbacks(declarations, callbacks));
                    })
                    .map_err(NativeCallError::Bridge)?;
                result.expect("cursor callback ran")
            }
            Self::Builtin(value) => crate::iteration::next_builtin(value)
                .ok_or_else(|| {
                    NativeCallError::Bridge(format!(
                        "{} is not a built-in iterator",
                        value.type_name()
                    ))
                })?
                .map_err(NativeCallError::Bridge),
            Self::Script { storage, next_fn } => {
                let receiver = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                    storage.clone(),
                    true,
                )));
                let opt = if let Some(func) = next_fn {
                    callbacks
                        .invoke(func, vec![receiver])
                        .map_err(NativeCallError::Callback)?
                } else {
                    callbacks
                        .invoke_trait(
                            &receiver,
                            &Type::named("core::iter::Iterator"),
                            "next",
                            Vec::new(),
                        )
                        .map_err(NativeCallError::Callback)?
                        .ok_or_else(|| {
                            NativeCallError::Bridge(
                                "script iterator has no Iterator::next implementation".into(),
                            )
                        })?
                };
                dynamic_option::take_owned_with_definitions(
                    opt,
                    &declarations.structs,
                    &declarations.enums,
                )
                .map_err(NativeCallError::Bridge)
            }
        }
    }
}
