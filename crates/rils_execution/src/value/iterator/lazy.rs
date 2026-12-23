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
    Take {
        remaining: usize,
    },
    Skip {
        remaining: usize,
    },
    Enumerate {
        index: usize,
    },
    Map {
        func: Value,
    },
    Filter {
        func: Value,
    },
    FilterMap {
        func: Value,
    },
    Zip {
        second: Box<LazySource>,
    },
    Chain {
        first_done: bool,
        second: Box<LazySource>,
    },
    FlatMap {
        func: Value,
        current_inner: Option<Box<LazySource>>,
    },
    Flatten {
        current_inner: Option<Box<LazySource>>,
    },
    TakeWhile {
        func: Value,
        done: bool,
    },
    SkipWhile {
        func: Value,
        skipping: bool,
    },
    Copied,
    Cloned,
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
            LazyKind::Zip { second } => {
                let Some(left) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let Some(right) = second.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let tuple_ty = if matches!(output_item_type, Type::Tuple(fields) if fields.len() == 2)
                {
                    output_item_type.clone()
                } else {
                    let left_ty = Type::of_value(&left).ok_or_else(|| {
                        NativeCallError::Bridge("zip left item has no concrete type".into())
                    })?;
                    let right_ty = Type::of_value(&right).ok_or_else(|| {
                        NativeCallError::Bridge("zip right item has no concrete type".into())
                    })?;
                    Type::Tuple(vec![left_ty, right_ty])
                };
                let tuple = declarations
                    .storage()
                    .construct_tuple(&tuple_ty, vec![left, right])
                    .map_err(NativeCallError::Bridge)?;
                Ok(Some(tuple))
            }
            LazyKind::Chain { first_done, second } => {
                if !*first_done {
                    if let Some(item) = self.source.next_value(declarations, callbacks)? {
                        return Ok(Some(item));
                    }
                    *first_done = true;
                }
                second.next_value(declarations, callbacks)
            }
            LazyKind::FlatMap {
                func,
                current_inner,
            } => loop {
                if let Some(inner) = current_inner.as_mut() {
                    if let Some(item) = inner.next_value(declarations, callbacks)? {
                        return Ok(Some(item));
                    }
                    *current_inner = None;
                }
                let Some(outer_item) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let iterable = callbacks
                    .invoke(func, vec![outer_item])
                    .map_err(NativeCallError::Callback)?;
                let inner_source =
                    LazySource::into_from_iterable(iterable, declarations, callbacks)?;
                *current_inner = Some(Box::new(inner_source));
            },
            LazyKind::Flatten { current_inner } => loop {
                if let Some(inner) = current_inner.as_mut() {
                    if let Some(item) = inner.next_value(declarations, callbacks)? {
                        return Ok(Some(item));
                    }
                    *current_inner = None;
                }
                let Some(iterable) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let inner_source =
                    LazySource::into_from_iterable(iterable, declarations, callbacks)?;
                *current_inner = Some(Box::new(inner_source));
            },
            LazyKind::TakeWhile { func, done } => {
                if *done {
                    return Ok(None);
                }
                let Some(item) = self.source.next_value(declarations, callbacks)? else {
                    *done = true;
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
                    NativeCallError::Bridge("take_while predicate must return bool".into())
                })?;
                if keep {
                    let item = slot.borrow_mut().take().map_err(|_| {
                        NativeCallError::Bridge("take_while item is still borrowed or moved".into())
                    })?;
                    Ok(Some(item))
                } else {
                    *done = true;
                    Ok(None)
                }
            }
            LazyKind::SkipWhile { func, skipping } => {
                if !*skipping {
                    return self.source.next_value(declarations, callbacks);
                }
                loop {
                    let Some(item) = self.source.next_value(declarations, callbacks)? else {
                        *skipping = false;
                        return Ok(None);
                    };
                    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
                    slot.borrow_mut().initialize(item);
                    let arg_ref = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                        slot.clone(),
                        false,
                    )));
                    let skip_val = callbacks
                        .invoke(func, vec![arg_ref])
                        .map_err(NativeCallError::Callback)?;
                    let skip = skip_val.get_cloned::<bool>().map_err(|_| {
                        NativeCallError::Bridge("skip_while predicate must return bool".into())
                    })?;
                    if !skip {
                        *skipping = false;
                        let item = slot.borrow_mut().take().map_err(|_| {
                            NativeCallError::Bridge(
                                "skip_while item is still borrowed or moved".into(),
                            )
                        })?;
                        return Ok(Some(item));
                    }
                }
            }
            LazyKind::Copied => {
                let Some(item_ref) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let reference = item_ref.as_reference().ok_or_else(|| {
                    NativeCallError::Bridge("copied requires an iterator yielding &T".into())
                })?;
                if reference.mutable {
                    return Err(NativeCallError::Bridge(
                        "copied requires an immutable reference &T".into(),
                    ));
                }
                let copied = reference.read().map_err(NativeCallError::Bridge)?;
                Ok(Some(copied))
            }
            LazyKind::Cloned => {
                let Some(item_ref) = self.source.next_value(declarations, callbacks)? else {
                    return Ok(None);
                };
                let reference = item_ref.as_reference().ok_or_else(|| {
                    NativeCallError::Bridge("cloned requires an iterator yielding &T".into())
                })?;
                if reference.mutable {
                    return Err(NativeCallError::Bridge(
                        "cloned requires an immutable reference &T".into(),
                    ));
                }
                let cloned = crate::runtime_builtins::context_call::clone_with_callbacks(
                    &item_ref,
                    declarations,
                    callbacks,
                )?;
                Ok(Some(cloned))
            }
        }
    }

    pub(crate) fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        self.source.visit_values(visit);
        match &self.kind {
            LazyKind::Map { func }
            | LazyKind::Filter { func }
            | LazyKind::FilterMap { func }
            | LazyKind::TakeWhile { func, .. }
            | LazyKind::SkipWhile { func, .. } => {
                visit(func);
            }
            LazyKind::Zip { second } | LazyKind::Chain { second, .. } => {
                second.visit_values(visit);
            }
            LazyKind::FlatMap {
                func,
                current_inner,
            } => {
                visit(func);
                if let Some(inner) = current_inner {
                    inner.visit_values(visit);
                }
            }
            LazyKind::Flatten { current_inner } => {
                if let Some(inner) = current_inner {
                    inner.visit_values(visit);
                }
            }
            LazyKind::Take { .. }
            | LazyKind::Skip { .. }
            | LazyKind::Enumerate { .. }
            | LazyKind::Copied
            | LazyKind::Cloned => {}
        }
    }

    pub(crate) fn has_active_references(&self) -> bool {
        self.source.has_active_references()
            || match &self.kind {
                LazyKind::Map { func }
                | LazyKind::Filter { func }
                | LazyKind::FilterMap { func }
                | LazyKind::TakeWhile { func, .. }
                | LazyKind::SkipWhile { func, .. } => func.has_active_references(),
                LazyKind::Zip { second } | LazyKind::Chain { second, .. } => {
                    second.has_active_references()
                }
                LazyKind::FlatMap {
                    func,
                    current_inner,
                } => {
                    func.has_active_references()
                        || current_inner
                            .as_ref()
                            .is_some_and(|inner| inner.has_active_references())
                }
                LazyKind::Flatten { current_inner } => current_inner
                    .as_ref()
                    .is_some_and(|inner| inner.has_active_references()),
                LazyKind::Take { .. }
                | LazyKind::Skip { .. }
                | LazyKind::Enumerate { .. }
                | LazyKind::Copied
                | LazyKind::Cloned => false,
            }
    }

    pub(crate) fn is_partially_moved(&self) -> bool {
        self.source.is_partially_moved()
            || match &self.kind {
                LazyKind::Map { func }
                | LazyKind::Filter { func }
                | LazyKind::FilterMap { func }
                | LazyKind::TakeWhile { func, .. }
                | LazyKind::SkipWhile { func, .. } => func.is_partially_moved(),
                LazyKind::Zip { second } | LazyKind::Chain { second, .. } => {
                    second.is_partially_moved()
                }
                LazyKind::FlatMap {
                    func,
                    current_inner,
                } => {
                    func.is_partially_moved()
                        || current_inner
                            .as_ref()
                            .is_some_and(|inner| inner.is_partially_moved())
                }
                LazyKind::Flatten { current_inner } => current_inner
                    .as_ref()
                    .is_some_and(|inner| inner.is_partially_moved()),
                LazyKind::Take { .. }
                | LazyKind::Skip { .. }
                | LazyKind::Enumerate { .. }
                | LazyKind::Copied
                | LazyKind::Cloned => false,
            }
    }
}

impl LazySource {
    pub(crate) fn into_from_iterable<E>(
        value: Value,
        declarations: &NativeOwnedContext,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Self, NativeCallError<E>> {
        if let Value::Native(object) = &value
            && object.with::<NativeCursor, _>(|_| ()).is_ok()
        {
            return Ok(Self::CursorObject(object.clone()));
        }
        if crate::value::native_ops::declared_method(&value, crate::value::native_ops::NEXT)
            .is_some()
        {
            return Ok(Self::Builtin(value));
        }
        if let Some(member) = crate::value::native_ops::declared_method(&value, "into_iter")
            && let Some(symbol) = member.native_symbol
        {
            let iter = crate::runtime_builtins::call_native_owned_symbol(
                symbol,
                vec![value],
                declarations,
            )
            .ok_or_else(|| NativeCallError::Bridge(format!("native `{symbol}` is unavailable")))?
            .map_err(NativeCallError::Bridge)?;
            return Self::from_iterator_value(iter);
        }
        let converted = callbacks
            .invoke_owned_trait(
                value,
                &Type::named("core::iter::IntoIterator"),
                "into_iter",
                Vec::new(),
            )
            .map_err(NativeCallError::Callback)?;
        let Some(iter) = converted else {
            return Err(NativeCallError::Bridge(
                "value does not implement IntoIterator".into(),
            ));
        };
        Self::from_iterator_value(iter)
    }

    fn from_iterator_value<E>(value: Value) -> Result<Self, NativeCallError<E>> {
        if let Value::Native(object) = &value
            && object.with::<NativeCursor, _>(|_| ()).is_ok()
        {
            return Ok(Self::CursorObject(object.clone()));
        }
        if crate::value::native_ops::declared_method(&value, crate::value::native_ops::NEXT)
            .is_some()
        {
            return Ok(Self::Builtin(value));
        }
        let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        storage.borrow_mut().initialize(value);
        Ok(Self::Script {
            storage,
            next_fn: None,
        })
    }

    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        match self {
            Self::CursorObject(object) => visit(&Value::Native(object.clone())),
            Self::Builtin(value) => visit(value),
            Self::Script { storage, next_fn } => {
                if let Ok(value) = storage.borrow().read() {
                    visit(&value);
                }
                if let Some(func) = next_fn {
                    visit(func);
                }
            }
        }
    }

    fn has_active_references(&self) -> bool {
        match self {
            Self::CursorObject(object) => Value::Native(object.clone()).has_active_references(),
            Self::Builtin(value) => value.has_active_references(),
            Self::Script { storage, next_fn } => {
                storage
                    .borrow()
                    .with_value(|value| Ok(value.has_active_references()))
                    .unwrap_or(false)
                    || next_fn.as_ref().is_some_and(Value::has_active_references)
            }
        }
    }

    fn is_partially_moved(&self) -> bool {
        match self {
            Self::CursorObject(object) => Value::Native(object.clone()).is_partially_moved(),
            Self::Builtin(value) => value.is_partially_moved(),
            Self::Script { storage, next_fn } => {
                storage
                    .borrow()
                    .with_value(|value| Ok(value.is_partially_moved()))
                    .unwrap_or(false)
                    || next_fn.as_ref().is_some_and(Value::is_partially_moved)
            }
        }
    }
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
