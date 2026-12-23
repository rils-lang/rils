//! Ordered map methods use the declaration's entry schema and comparison policy.
use super::*;
use crate::storage::SequenceMutation;
use crate::storage::{MapBoundary, MapClone, MapInsert, MapRemove, MapSearch};

impl<C: NativeCallContext> MapInsert<C::Value, C::Value> for OrderedAccess<'_, C> {
    type InsertOutput = Result<Option<DynamicValue>, C::Error>;
    fn insert(&mut self, key: C::Value, value: C::Value, policy: KeyPolicy) -> Self::InsertOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        let (index, present, layout) = self.position(&key)?;
        let value_layout = self.schema.parameter_layout(&layout, 1)?;
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, value_layout)?;
        if present {
            let steps = self.schema.parameter_path(1)?;
            drop(key);
            return self.context.borrow().install_storage_value(
                self.owner,
                value,
                |mut storage, value| {
                    storage.sequence_borrows()?.check_structural_mutation()?;
                    let mut item = storage.project(DynamicPathStep::Index(index))?;
                    for step in steps {
                        // Reborrow each field through the complete path below.
                        item = item.into_project(step)?;
                    }
                    item.replace_value(value).map(Some)
                },
            );
        }
        let key_layout = self.schema.parameter_layout(&layout, 0)?;
        let key = self.context.borrow_mut().encode_owned(key, key_layout)?;
        let entry = self
            .schema
            .build_entry(layout.sequence_item()?.clone(), vec![key, value])?;
        self.context
            .borrow()
            .install_storage_value(self.owner, entry, |mut storage, entry| {
                storage.insert_sequence_item(index, entry)
            })?;
        Ok(None)
    }
}

impl<C: NativeCallContext> MapRemove<C::Value> for OrderedAccess<'_, C> {
    type RemoveOutput = Result<Option<DynamicValue>, C::Error>;
    fn remove(&mut self, key: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        let (index, present, _) = self.position(key)?;
        if !present {
            return Ok(None);
        }
        let entry = self
            .context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| storage.take_sequence_item(index))?;
        Ok(Some(self.schema.take(entry, 1)?))
    }
}

impl<C: NativeCallContext> MapSearch<C::Value> for OrderedAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;
    fn contains_key(&self, key: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        self.position(key).map(|(_, present, _)| present)
    }
}

impl<C: NativeCallContext> MapClone<C::Value> for OrderedAccess<'_, C> {
    type CloneOutput = Result<Option<DynamicValue>, C::Error>;
    fn get_cloned(&self, key: &C::Value, policy: KeyPolicy) -> Self::CloneOutput {
        if !matches!(policy, KeyPolicy::Ordered) {
            return Err(String::from("ordered storage requires ordered policy").into());
        }
        let (index, present, layout) = self.position(key)?;
        if !present {
            return Ok(None);
        }
        self.clone_parameter(index, 1, self.schema.parameter_layout(&layout, 1)?)
            .map(Some)
    }
}

impl<C: NativeCallContext> MapBoundary for OrderedAccess<'_, C> {
    type BoundaryOutput = Result<Option<DynamicValue>, C::Error>;
    fn first_key_cloned(&self) -> Self::BoundaryOutput {
        let (length, layout) = self.sequence()?;
        if length == 0 {
            return Ok(None);
        }
        self.clone_parameter(0, 0, self.schema.parameter_layout(&layout, 0)?)
            .map(Some)
    }
    fn last_key_cloned(&self) -> Self::BoundaryOutput {
        let (length, layout) = self.sequence()?;
        if length == 0 {
            return Ok(None);
        }
        self.clone_parameter(length - 1, 0, self.schema.parameter_layout(&layout, 0)?)
            .map(Some)
    }
}

fn parts<V>(arguments: Vec<V>) -> Result<(V, Vec<V>), String> {
    let mut arguments = arguments.into_iter();
    Ok((
        arguments.next().ok_or("missing receiver")?,
        arguments.collect(),
    ))
}
fn option<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    parameter: usize,
    value: Option<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let item = context.read(owner, |read| match read {
        NativeRead::View(view) => schema.parameter_layout(view.layout()?.as_ref(), parameter),
        _ => Err("ordered collection requires native sequence storage".into()),
    })?;
    let layout = DynamicLayout::option(item)?;
    let result = match value {
        Some(value) => DynamicValue::some(layout, value)?,
        None => DynamicValue::none(layout)?,
    };
    context.publish(result)
}

pub fn map_insert<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let mut values = values.into_iter();
    let key = values.next().ok_or_else(|| String::from("missing key"))?;
    let value = values.next().ok_or_else(|| String::from("missing value"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let result =
        crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(storage)
            .insert(key, value)?;
    option(context, &owner, schema, 1, result)
}

pub fn map_remove<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let result =
        crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(storage)
            .remove(&key)?;
    option(context, &owner, schema, 1, result)
}

pub fn map_contains<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let result =
        crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(storage)
            .contains_key(&key)?;
    publish_bool(context, result)
}

pub fn map_get_cloned<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let storage = OrderedAccess {
        context: Rc::new(RefCell::new(context)),
        owner: &owner,
        schema,
    };
    let result =
        crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(storage)
            .get_cloned(&key)?;
    option(context, &owner, schema, 1, result)
}

pub fn map_get<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_ref(context, &owner, schema, 1, false, slot)
}

pub fn map_get_mut<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let _ = context.mutable_reference(&owner)?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_ref(context, &owner, schema, 1, true, slot)
}

pub fn map_get_key_value<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let (owner, values) = parts(arguments)?;
    let key = values
        .into_iter()
        .next()
        .ok_or_else(|| String::from("missing key"))?;
    let slot = super::lookup_slot(context, &owner, schema, &key)?;
    super::super::lookup::publish_option_key_value_ref(context, &owner, schema, slot)
}

macro_rules! boundary_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let owner = arguments
                .into_iter()
                .next()
                .ok_or_else(|| String::from("missing receiver"))?;
            let storage = OrderedAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result =
                crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(
                    storage,
                )
                .$method()?;
            option(context, &owner, schema, 0, result)
        }
    };
}
boundary_handler!(map_first_key_cloned, first_key_cloned);
boundary_handler!(map_last_key_cloned, last_key_cloned);

fn publish_entry_option<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    value: Option<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let entry_layout = context.read(owner, |read| match read {
        NativeRead::View(view) => {
            let layout = view.layout()?;
            schema.validate(&layout)?;
            layout.sequence_item()
        }
        _ => Err("ordered collection requires native sequence storage".into()),
    })?;
    let layout = DynamicLayout::option(entry_layout)?;
    context.publish(match value {
        Some(value) => DynamicValue::some(layout, value)?,
        None => DynamicValue::none(layout)?,
    })
}

macro_rules! pop_boundary_handler {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let owner = arguments
                .into_iter()
                .next()
                .ok_or_else(|| String::from("missing receiver"))?;
            let storage = OrderedAccess {
                context: Rc::new(RefCell::new(&mut *context)),
                owner: &owner,
                schema,
            };
            let result =
                crate::stdlib::collections::BTreeMap::<C::Value, C::Value, _>::with_storage(
                    storage,
                )
                .$method()?;
            publish_entry_option(context, &owner, schema, result)
        }
    };
}
pop_boundary_handler!(map_pop_first, pop_first);
pop_boundary_handler!(map_pop_last, pop_last);
