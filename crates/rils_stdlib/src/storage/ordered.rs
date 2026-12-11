//! Context-backed ordered storage; comparisons happen outside storage borrows.

use crate::storage::SequenceMutation;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::{EntrySchema, KeyPolicy, SetInsert, SetRemove, SetSearch};

mod heap;
mod map;
mod set;
pub use heap::{heap_peek_cloned, heap_pop, heap_push};
pub use map::{
    map_contains, map_first_key_cloned, map_get, map_get_cloned, map_get_key_value, map_get_mut,
    map_insert, map_last_key_cloned, map_pop_first, map_pop_last, map_remove,
};
pub use set::{
    set_difference, set_disjoint, set_first_cloned, set_intersection, set_last_cloned,
    set_pop_first, set_pop_last, set_subset, set_superset, set_symmetric_difference, set_union,
};

struct OrderedAccess<'a, C: NativeCallContext> {
    context: Rc<RefCell<&'a mut C>>,
    owner: &'a C::Value,
    schema: &'a EntrySchema,
}

impl<C: NativeCallContext> SetRemove<C::Value> for OrderedAccess<'_, C> {
    type RemoveOutput = Result<bool, C::Error>;

    fn remove(&mut self, value: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        let (index, present, _) = self.position(value)?;
        if present {
            self.context
                .borrow()
                .with_storage_mut(self.owner, |mut storage| storage.take_sequence_item(index))?;
        }
        Ok(present)
    }
}

impl<C: NativeCallContext> SetSearch<C::Value> for OrderedAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;

    fn contains(&self, value: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        self.position(value).map(|(_, present, _)| present)
    }
}

impl<C: NativeCallContext> OrderedAccess<'_, C> {
    fn lease(&self) -> Result<rils_value::SequenceIteratorLease, C::Error> {
        self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("ordered collection requires native sequence storage".into());
            };
            view.sequence_borrows()?.begin_iteration()
        })
    }

    fn sequence(&self) -> Result<(usize, Rc<DynamicLayout>), C::Error> {
        self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("ordered collection requires native sequence storage".into());
            };
            let layout = view.layout()?;
            self.schema.validate(&layout)?;
            Ok((view.sequence_len()?, layout))
        })
    }

    fn position(&self, key: &C::Value) -> Result<(usize, bool, Rc<DynamicLayout>), C::Error> {
        let _lease = self.lease()?;
        let (length, layout) = self.sequence()?;
        for index in 0..length {
            let mut context = self.context.borrow_mut();
            let entry = context.project(self.owner, DynamicPathStep::Index(index))?;
            let mut key_ref = entry;
            for step in self.schema.parameter_path(0)? {
                key_ref = context.project(&key_ref, step)?;
            }
            match crate::stdlib::comparison::context::compare(&mut **context, &key_ref, key)? {
                Ordering::Equal => return Ok((index, true, layout)),
                Ordering::Greater => return Ok((index, false, layout)),
                Ordering::Less => {}
            }
        }
        Ok((length, false, layout))
    }

    fn parameter(&self, index: usize, parameter: usize) -> Result<C::Value, C::Error> {
        let context = self.context.borrow();
        let mut value = context.project(self.owner, DynamicPathStep::Index(index))?;
        for step in self.schema.parameter_path(parameter)? {
            value = context.project(&value, step)?;
        }
        Ok(value)
    }

    fn clone_parameter(
        &self,
        index: usize,
        parameter: usize,
        layout: Rc<DynamicLayout>,
    ) -> Result<DynamicValue, C::Error> {
        let value = self.parameter(index, parameter)?;
        let mut context = self.context.borrow_mut();
        let cloned = crate::stdlib::clone::context::clone_value(&mut **context, &value)?;
        context.encode_owned(cloned, layout)
    }

    fn pop_entry(&mut self, first: bool) -> Result<Option<DynamicValue>, C::Error> {
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| {
                let len = storage.sequence_len()?;
                if len == 0 {
                    return Ok(None);
                }
                let index = if first { 0 } else { len - 1 };
                storage.take_sequence_item(index).map(Some)
            })
    }
}

impl<C: NativeCallContext> super::SequencePopBoundary for OrderedAccess<'_, C> {
    type PopBoundaryOutput = Result<Option<DynamicValue>, C::Error>;

    fn pop_first(&mut self) -> Self::PopBoundaryOutput {
        self.pop_entry(true)
    }

    fn pop_last(&mut self) -> Self::PopBoundaryOutput {
        self.pop_entry(false)
    }
}

impl<C: NativeCallContext> SetInsert<C::Value> for OrderedAccess<'_, C> {
    type InsertOutput = Result<bool, C::Error>;

    fn insert(&mut self, value: C::Value, policy: KeyPolicy) -> Self::InsertOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        let (index, present, layout) = self.position(&value)?;
        if present {
            return Ok(false);
        }
        let element_layout = self.schema.parameter_layout(&layout, 0)?;
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, element_layout)?;
        let entry = self
            .schema
            .build_entry(layout.sequence_item()?.clone(), vec![value])?;
        self.context
            .borrow()
            .install_storage_value(self.owner, entry, |mut storage, entry| {
                storage.insert_sequence_item(index, entry)
            })?;
        Ok(true)
    }
}

/// Invoke the declaration's actual method with the generic ordered storage backend.
pub fn set_insert<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| String::from("missing receiver"))?;
    let value = arguments
        .next()
        .ok_or_else(|| String::from("missing value"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let inserted =
        crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(storage).insert(value)?;
    let layout = DynamicLayout::copy_of::<bool>(rils_syntax::Type::Bool);
    context.publish(DynamicValue::from_rust(layout, inserted)?)
}

pub fn set_remove<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| String::from("missing receiver"))?;
    let value = arguments
        .next()
        .ok_or_else(|| String::from("missing value"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let removed = crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(storage)
        .remove(&value)?;
    publish_bool(context, removed)
}

pub fn set_contains<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| String::from("missing receiver"))?;
    let value = arguments
        .next()
        .ok_or_else(|| String::from("missing value"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let contains = crate::stdlib::collections::BTreeSet::<C::Value, _>::with_storage(storage)
        .contains(&value)?;
    publish_bool(context, contains)
}

fn publish_bool<C: NativeCallContext>(context: &C, value: bool) -> Result<C::Value, C::Error> {
    let layout = DynamicLayout::copy_of::<bool>(rils_syntax::Type::Bool);
    context.publish(DynamicValue::from_rust(layout, value)?)
}

pub(super) fn lookup_slot<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    schema: &EntrySchema,
    key: &C::Value,
) -> Result<Option<usize>, C::Error> {
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner,
        schema,
    };
    let (slot, present, _) = storage.position(key)?;
    Ok(present.then_some(slot))
}

pub fn set_get<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| String::from("missing receiver"))?;
    let value = arguments
        .next()
        .ok_or_else(|| String::from("missing value"))?;
    let slot = lookup_slot(context, &owner, schema, &value)?;
    super::lookup::publish_option_ref(context, &owner, schema, 0, false, slot)
}
