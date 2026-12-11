//! Hash collection storage through declared Hash and PartialEq callbacks.

use std::{cell::RefCell, rc::Rc};

use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue, SequenceBackend};

use super::{Contiguous, EntrySchema, KeyPolicy, SequenceStorage, SetInsert, SetRemove, SetSearch};

mod index;
mod map;
mod set;
pub(super) use index::KeyIndex;
pub use map::{
    map_contains, map_eq, map_equal_values, map_get, map_get_cloned, map_get_key_value,
    map_get_mut, map_insert, map_keys_cloned, map_remove, map_values_cloned,
};
pub use set::{
    set_difference, set_disjoint, set_eq, set_equal_values, set_intersection, set_subset,
    set_superset, set_symmetric_difference, set_union,
};

struct HashAccess<'a, C: NativeCallContext> {
    context: Rc<RefCell<&'a mut C>>,
    owner: &'a C::Value,
    schema: &'a EntrySchema,
}

struct KeyPosition {
    hash: u64,
    slot: Option<usize>,
    layout: Rc<DynamicLayout>,
}

impl<C: NativeCallContext> HashAccess<'_, C> {
    fn read_entries<R>(
        &self,
        read: impl FnOnce(&Contiguous, Rc<DynamicLayout>) -> Result<R, String>,
    ) -> Result<R, C::Error> {
        self.context.borrow().read(self.owner, |value| {
            let NativeRead::View(view) = value else {
                return Err("hash collection requires native sequence storage".into());
            };
            let layout = view.layout()?;
            self.schema.validate(&layout)?;
            view.with_sequence_backend(|entries| read(entries, layout))
        })
    }

    fn write_entries<R>(
        &self,
        write: impl FnOnce(&mut Contiguous) -> Result<R, String>,
    ) -> Result<R, C::Error> {
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut view| view.with_sequence_backend(write))
    }

    fn install<R>(
        &self,
        input: DynamicValue,
        write: impl FnOnce(&mut Contiguous, DynamicValue) -> Result<R, String>,
    ) -> Result<R, C::Error> {
        self.context
            .borrow()
            .install_storage_value(self.owner, input, |mut view, input| {
                view.with_sequence_backend(|entries| write(entries, input))
            })
    }

    fn lease(&self) -> Result<rils_value::SequenceIteratorLease, C::Error> {
        self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("hash collection requires native sequence storage".into());
            };
            view.sequence_borrows()?.begin_iteration()
        })
    }
    fn sequence(&self) -> Result<(usize, Rc<DynamicLayout>), C::Error> {
        self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("hash collection requires native sequence storage".into());
            };
            let layout = view.layout()?;
            self.schema.validate(&layout)?;
            Ok((view.sequence_len()?, layout))
        })
    }

    fn parameter(&self, index: usize, parameter: usize) -> Result<C::Value, C::Error> {
        let context = self.context.borrow();
        let mut value = context.project(self.owner, DynamicPathStep::Index(index))?;
        for step in self.schema.parameter_path(parameter)? {
            value = context.project(&value, step)?;
        }
        Ok(value)
    }

    fn position(&self, key: &C::Value) -> Result<KeyPosition, C::Error> {
        let (layout, _lease, length, cached) = self.read_entries(|storage, layout| {
            Ok((
                layout,
                storage.borrows().begin_iteration()?,
                storage.len(),
                storage.key_index().cloned(),
            ))
        })?;
        let expected = self.schema.parameter_layout(&layout, 0)?;
        self.context.borrow().read(key, |read| {
            let compatible = match read {
                NativeRead::View(view) => expected.compatible_with(view.layout()?.as_ref()),
                NativeRead::Leaf(leaf) => expected.rils_type() == leaf.rils_type(),
                NativeRead::Str(_) => {
                    matches!(
                        expected.rils_type(),
                        rils_syntax::Type::String | rils_syntax::Type::Str
                    )
                }
                NativeRead::Host(ty) => expected.rils_type() == &ty,
            };
            if compatible {
                Ok(())
            } else {
                Err(format!("collection key expects {}", expected.rils_type()))
            }
        })?;
        let hash = crate::stdlib::hash::context::digest(&mut **self.context.borrow_mut(), key)?;
        if length == 0 {
            return Ok(KeyPosition {
                hash,
                slot: None,
                layout,
            });
        }
        let index = match cached {
            Some(index) => index,
            None => {
                // Bulk-built entries (e.g. set algebra) first acquire their hashes
                // here. Publish only after every callback succeeds. The lease keeps
                // slots stable without holding a storage borrow across script calls.
                let mut built = KeyIndex::default();
                for slot in 0..length {
                    let stored = self.parameter(slot, 0)?;
                    built.push(crate::stdlib::hash::context::digest(
                        &mut **self.context.borrow_mut(),
                        &stored,
                    )?);
                }
                self.read_entries(|storage, _| Ok(storage.publish_index(built)))?
            }
        };
        for slot in index.candidates(hash) {
            let existing = self.parameter(slot, 0)?;
            if crate::stdlib::comparison::context::test_partial_equal(
                &mut **self.context.borrow_mut(),
                &existing,
                key,
                false,
            )? {
                return Ok(KeyPosition {
                    hash,
                    slot: Some(slot),
                    layout,
                });
            }
        }
        Ok(KeyPosition {
            hash,
            slot: None,
            layout,
        })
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
}

fn hash_policy<E: From<String>>(policy: KeyPolicy) -> Result<(), E> {
    if matches!(policy, KeyPolicy::Hash) {
        Ok(())
    } else {
        Err("hash storage requires hash policy".to_owned().into())
    }
}

impl<C: NativeCallContext> SetInsert<C::Value> for HashAccess<'_, C> {
    type InsertOutput = Result<bool, C::Error>;
    fn insert(&mut self, value: C::Value, policy: KeyPolicy) -> Self::InsertOutput {
        hash_policy(policy)?;
        let position = self.position(&value)?;
        if position.slot.is_some() {
            return Ok(false);
        }
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, self.schema.parameter_layout(&position.layout, 0)?)?;
        let entry = self
            .schema
            .build_entry(position.layout.sequence_item()?, vec![value])?;
        self.install(entry, |storage, entry| {
            storage.push_hashed(position.hash, entry)
        })?;
        Ok(true)
    }
}

impl<C: NativeCallContext> SetRemove<C::Value> for HashAccess<'_, C> {
    type RemoveOutput = Result<bool, C::Error>;
    fn remove(&mut self, value: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        hash_policy(policy)?;
        let Some(slot) = self.position(value)?.slot else {
            return Ok(false);
        };
        self.write_entries(|storage| storage.swap_remove(slot))?;
        Ok(true)
    }
}

impl<C: NativeCallContext> SetSearch<C::Value> for HashAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;
    fn contains(&self, value: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        hash_policy(policy)?;
        Ok(self.position(value)?.slot.is_some())
    }
}

fn publish_bool<C: NativeCallContext>(context: &C, value: bool) -> Result<C::Value, C::Error> {
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(rils_syntax::Type::Bool),
        value,
    )?)
}

macro_rules! set_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let mut arguments = arguments.into_iter();
            let owner = arguments
                .next()
                .ok_or_else(|| "missing receiver".to_owned())?;
            let value = arguments.next().ok_or_else(|| "missing value".to_owned())?;
            let storage = HashAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result = crate::stdlib::collections::HashSet::<C::Value, _>::with_storage(storage)
                .$method(value)?;
            publish_bool(context, result)
        }
    };
}
set_handler!(set_insert, insert);

macro_rules! set_query_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let mut arguments = arguments.into_iter();
            let owner = arguments
                .next()
                .ok_or_else(|| "missing receiver".to_owned())?;
            let value = arguments.next().ok_or_else(|| "missing value".to_owned())?;
            let storage = HashAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result = crate::stdlib::collections::HashSet::<C::Value, _>::with_storage(storage)
                .$method(&value)?;
            publish_bool(context, result)
        }
    };
}
set_query_handler!(set_remove, remove);
set_query_handler!(set_contains, contains);

pub(super) fn lookup_slot<C: NativeCallContext>(
    context: &mut C,
    owner: &C::Value,
    schema: &EntrySchema,
    key: &C::Value,
) -> Result<Option<usize>, C::Error> {
    let storage = HashAccess {
        context: Rc::new(RefCell::new(context)),
        owner,
        schema,
    };
    Ok(storage.position(key)?.slot)
}

pub fn set_get<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| "missing receiver".to_owned())?;
    let value = arguments.next().ok_or_else(|| "missing value".to_owned())?;
    let slot = lookup_slot(context, &owner, schema, &value)?;
    super::lookup::publish_option_ref(context, &owner, schema, 0, false, slot)
}
