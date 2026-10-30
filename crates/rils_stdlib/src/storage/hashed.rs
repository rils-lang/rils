//! Hash collection storage through declared Hash and PartialEq callbacks.

use std::{cell::RefCell, rc::Rc};

use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::{EntrySchema, KeyPolicy, SetInsert, SetRemove, SetSearch};

mod map;
mod set;
pub use map::{map_contains, map_get_cloned, map_insert, map_remove};
pub use set::{
    set_difference, set_disjoint, set_intersection, set_subset, set_superset,
    set_symmetric_difference, set_union,
};

struct HashAccess<'a, C: NativeCallContext> {
    context: Rc<RefCell<&'a mut C>>,
    owner: &'a C::Value,
    schema: &'a EntrySchema,
}

impl<C: NativeCallContext> HashAccess<'_, C> {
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

    fn position(&self, key: &C::Value) -> Result<(usize, bool, Rc<DynamicLayout>), C::Error> {
        let lease = self.lease()?;
        let (length, layout) = self.sequence()?;
        let expected = self.schema.parameter_layout(&layout, 0)?;
        self.context.borrow().read(key, |read| {
            let compatible = match read {
                NativeRead::View(view) => expected.compatible_with(view.layout()?.as_ref()),
                NativeRead::Leaf(leaf) => expected.rils_type() == leaf.rils_type(),
                NativeRead::Host(ty) => expected.rils_type() == &ty,
            };
            if compatible {
                Ok(())
            } else {
                Err(format!("collection key expects {}", expected.rils_type()))
            }
        })?;
        let hash = crate::stdlib::hash::context::digest(&mut **self.context.borrow_mut(), key)?;
        for index in 0..length {
            let existing = self.parameter(index, 0)?;
            let mut context = self.context.borrow_mut();
            let existing_hash = crate::stdlib::hash::context::digest(&mut **context, &existing)?;
            if hash == existing_hash
                && crate::stdlib::comparison::context::test_partial_equal(
                    &mut **context,
                    &existing,
                    key,
                    false,
                )?
            {
                drop(lease);
                return Ok((index, true, layout));
            }
        }
        drop(lease);
        Ok((length, false, layout))
    }

    fn clone_parameter(
        &self,
        index: usize,
        parameter: usize,
        layout: Rc<DynamicLayout>,
    ) -> Result<DynamicValue, C::Error> {
        let value = self.parameter(index, parameter)?;
        let mut context = self.context.borrow_mut();
        let cloned = if let Some(result) = context.invoke_trait(
            &value,
            &rils_syntax::Type::named("core::clone::Clone"),
            "clone",
            vec![],
        )? {
            result
        } else {
            context.clone_referent(&value)?
        };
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
        let (index, present, layout) = self.position(&value)?;
        if present {
            return Ok(false);
        }
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, self.schema.parameter_layout(&layout, 0)?)?;
        let entry = self.schema.build_entry(
            layout
                .sequence_item()
                .ok_or_else(|| "collection requires sequence storage".to_owned())?
                .clone(),
            vec![value],
        )?;
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| {
                storage.insert_sequence_item(index, entry)
            })?;
        Ok(true)
    }
}

impl<C: NativeCallContext> SetRemove<C::Value> for HashAccess<'_, C> {
    type RemoveOutput = Result<bool, C::Error>;
    fn remove(&mut self, value: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        hash_policy(policy)?;
        let (index, present, _) = self.position(value)?;
        if present {
            self.context
                .borrow()
                .with_storage_mut(self.owner, |mut storage| storage.take_sequence_item(index))?;
        }
        Ok(present)
    }
}

impl<C: NativeCallContext> SetSearch<C::Value> for HashAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;
    fn contains(&self, value: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        hash_policy(policy)?;
        self.position(value).map(|(_, present, _)| present)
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
