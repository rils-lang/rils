//! Hash map methods preserve stored keys when equal keys replace values.
use super::*;
use crate::storage::{MapClone, MapInsert, MapKeys, MapRemove, MapSearch, MapValues};

impl<C: NativeCallContext> MapInsert<C::Value, C::Value> for HashAccess<'_, C> {
    type InsertOutput = Result<Option<DynamicValue>, C::Error>;
    fn insert(&mut self, key: C::Value, value: C::Value, policy: KeyPolicy) -> Self::InsertOutput {
        hash_policy(policy)?;
        let position = self.position(&key)?;
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, self.schema.parameter_layout(&position.layout, 1)?)?;
        if let Some(slot) = position.slot {
            let steps = self.schema.parameter_path(1)?;
            drop(key);
            return self
                .install(value, |storage, value| {
                    storage.replace_entry_value(slot, steps, value)
                })
                .map(Some);
        }
        let key = self
            .context
            .borrow_mut()
            .encode_owned(key, self.schema.parameter_layout(&position.layout, 0)?)?;
        let entry = self
            .schema
            .build_entry(position.layout.sequence_item()?, vec![key, value])?;
        self.install(entry, |storage, entry| {
            storage.push_hashed(position.hash, entry)
        })?;
        Ok(None)
    }
}

impl<C: NativeCallContext> MapRemove<C::Value> for HashAccess<'_, C> {
    type RemoveOutput = Result<Option<DynamicValue>, C::Error>;
    fn remove(&mut self, key: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        hash_policy(policy)?;
        let Some(slot) = self.position(key)?.slot else {
            return Ok(None);
        };
        let entry = self.write_entries(|storage| storage.swap_remove(slot))?;
        Ok(Some(self.schema.take(entry, 1)?))
    }
}

impl<C: NativeCallContext> MapSearch<C::Value> for HashAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;
    fn contains_key(&self, key: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        hash_policy(policy)?;
        Ok(self.position(key)?.slot.is_some())
    }
}

impl<C: NativeCallContext> MapClone<C::Value> for HashAccess<'_, C> {
    type CloneOutput = Result<Option<DynamicValue>, C::Error>;
    fn get_cloned(&self, key: &C::Value, policy: KeyPolicy) -> Self::CloneOutput {
        hash_policy(policy)?;
        let position = self.position(key)?;
        let Some(index) = position.slot else {
            return Ok(None);
        };
        self.clone_parameter(index, 1, self.schema.parameter_layout(&position.layout, 1)?)
            .map(Some)
    }
}

impl<C: NativeCallContext> HashAccess<'_, C> {
    fn clone_parameters(&self, parameter: usize) -> Result<Vec<DynamicValue>, C::Error> {
        // Keep the collection stable across user callbacks and release the lease on error.
        let _lease = self.lease()?;
        let (length, layout) = self.sequence()?;
        let item_layout = self.schema.parameter_layout(&layout, parameter)?;
        (0..length)
            .map(|index| self.clone_parameter(index, parameter, item_layout.clone()))
            .collect()
    }
}

impl<C: NativeCallContext> MapKeys for HashAccess<'_, C> {
    type KeysOutput = Result<Vec<DynamicValue>, C::Error>;
    fn keys_cloned(&self) -> Self::KeysOutput {
        self.clone_parameters(0)
    }
}

impl<C: NativeCallContext> MapValues for HashAccess<'_, C> {
    type ValuesOutput = Result<Vec<DynamicValue>, C::Error>;
    fn values_cloned(&self) -> Self::ValuesOutput {
        self.clone_parameters(1)
    }
}

macro_rules! map_cloned_iterator {
    ($name:ident, $method:ident, $parameter:expr) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let [owner]: [C::Value; 1] = arguments
                .try_into()
                .map_err(|_| String::from("map clone iterator expects one receiver"))?;
            let storage = HashAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let items =
                crate::stdlib::collections::HashMap::<C::Value, C::Value, _>::with_storage(storage)
                    .$method()?;
            let layout = context.read(&owner, |read| match read {
                NativeRead::View(view) => {
                    schema.parameter_layout(view.layout()?.as_ref(), $parameter)
                }
                _ => Err("hash collection requires native sequence storage".into()),
            })?;
            let iterator_type = crate::stdlib::iterator::iter_type(layout.rils_type().clone());
            context.publish_owned_iterator(iterator_type, layout, items)
        }
    };
}
map_cloned_iterator!(map_keys_cloned, keys_cloned, 0);
map_cloned_iterator!(map_values_cloned, values_cloned, 1);

fn option<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    value: Option<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let item = context.read(owner, |read| match read {
        NativeRead::View(view) => schema.parameter_layout(view.layout()?.as_ref(), 1),
        _ => Err("hash collection requires native sequence storage".into()),
    })?;
    let layout = DynamicLayout::option(item)?;
    context.publish(match value {
        Some(value) => DynamicValue::some(layout, value)?,
        None => DynamicValue::none(layout)?,
    })
}

pub fn map_insert<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| "missing receiver".to_owned())?;
    let key = arguments.next().ok_or_else(|| "missing key".to_owned())?;
    let value = arguments.next().ok_or_else(|| "missing value".to_owned())?;
    let storage = HashAccess {
        context: Rc::new(RefCell::new(&mut *context)),
        owner: &owner,
        schema,
    };
    let result =
        crate::stdlib::collections::HashMap::<C::Value, C::Value, _>::with_storage(storage)
            .insert(key, value)?;
    option(context, &owner, schema, result)
}

macro_rules! map_query {
    ($name:ident, $method:ident, $publish:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let mut arguments = arguments.into_iter();
            let owner = arguments
                .next()
                .ok_or_else(|| "missing receiver".to_owned())?;
            let key = arguments.next().ok_or_else(|| "missing key".to_owned())?;
            let storage = HashAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result =
                crate::stdlib::collections::HashMap::<C::Value, C::Value, _>::with_storage(storage)
                    .$method(&key)?;
            $publish(context, &owner, schema, result)
        }
    };
}
fn boolean<C: NativeCallContext>(
    context: &C,
    _: &C::Value,
    _: &EntrySchema,
    value: bool,
) -> Result<C::Value, C::Error> {
    publish_bool(context, value)
}
map_query!(map_remove, remove, option);
map_query!(map_contains, contains_key, boolean);
map_query!(map_get_cloned, get_cloned, option);

pub fn map_get<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| "missing receiver".to_owned())?;
    let key = arguments.next().ok_or_else(|| "missing key".to_owned())?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_ref(context, &owner, schema, 1, false, slot)
}

pub fn map_get_mut<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| "missing receiver".to_owned())?;
    let key = arguments.next().ok_or_else(|| "missing key".to_owned())?;
    let _ = context.mutable_reference(&owner)?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_ref(context, &owner, schema, 1, true, slot)
}

pub fn map_get_key_value<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let mut arguments = arguments.into_iter();
    let owner = arguments
        .next()
        .ok_or_else(|| "missing receiver".to_owned())?;
    let key = arguments.next().ok_or_else(|| "missing key".to_owned())?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_key_value_ref(context, &owner, schema, slot)
}

const HASH_MAP_SCHEMA: EntrySchema = EntrySchema {
    target: None,
    owner: "HashMap",
    parameters: 2,
    entry: crate::storage::EntryShape::Tuple(&[
        crate::storage::EntryShape::Parameter(0),
        crate::storage::EntryShape::Parameter(1),
    ]),
};

impl<C: NativeCallContext> HashAccess<'_, C> {
    fn map_equal(&self, other: &Self) -> Result<bool, C::Error> {
        let _left_lease = self.lease()?;
        let _right_lease = other.lease()?;
        let (left_len, left_layout) = self.sequence()?;
        let (right_len, right_layout) = other.sequence()?;
        if !left_layout.compatible_with(&right_layout) {
            return Err("map operands have different native layouts"
                .to_owned()
                .into());
        }
        if left_len != right_len {
            return Ok(false);
        }
        for index in 0..left_len {
            let key = self.parameter(index, 0)?;
            let Some(other_slot) = other.position(&key)?.slot else {
                return Ok(false);
            };
            let left_value = self.parameter(index, 1)?;
            let right_value = other.parameter(other_slot, 1)?;
            if !crate::stdlib::comparison::context::test_partial_equal(
                &mut **self.context.borrow_mut(),
                &left_value,
                &right_value,
                false,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub fn map_equal_values<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<bool, C::Error> {
    let shared = Rc::new(RefCell::new(&mut *context));
    let a = HashAccess {
        context: shared.clone(),
        owner: left,
        schema: &HASH_MAP_SCHEMA,
    };
    let b = HashAccess {
        context: shared.clone(),
        owner: right,
        schema: &HASH_MAP_SCHEMA,
    };
    a.map_equal(&b)
}

pub fn map_eq<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let [left, right]: [C::Value; 2] = arguments
        .try_into()
        .map_err(|_| String::from("map equality expects two arguments"))?;
    let shared = Rc::new(RefCell::new(&mut *context));
    let a = HashAccess {
        context: shared.clone(),
        owner: &left,
        schema,
    };
    let b = HashAccess {
        context: shared.clone(),
        owner: &right,
        schema,
    };
    let result = a.map_equal(&b)?;
    drop(shared);
    publish_bool(context, result)
}
