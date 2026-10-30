//! Hash map methods preserve stored keys when equal keys replace values.
use super::*;
use crate::storage::{MapClone, MapInsert, MapRemove, MapSearch};

impl<C: NativeCallContext> MapInsert<C::Value, C::Value> for HashAccess<'_, C> {
    type InsertOutput = Result<Option<DynamicValue>, C::Error>;
    fn insert(&mut self, key: C::Value, value: C::Value, policy: KeyPolicy) -> Self::InsertOutput {
        hash_policy(policy)?;
        let (index, present, layout) = self.position(&key)?;
        let value = self
            .context
            .borrow_mut()
            .encode_owned(value, self.schema.parameter_layout(&layout, 1)?)?;
        if present {
            let steps = self.schema.parameter_path(1)?;
            drop(key);
            return self
                .context
                .borrow()
                .with_storage_mut(self.owner, |mut storage| {
                    storage.sequence_borrows()?.check_structural_mutation()?;
                    let mut item = storage.project(DynamicPathStep::Index(index))?;
                    for step in steps {
                        item = item.into_project(step)?;
                    }
                    item.replace_value(value).map(Some)
                });
        }
        let key = self
            .context
            .borrow_mut()
            .encode_owned(key, self.schema.parameter_layout(&layout, 0)?)?;
        let entry = self.schema.build_entry(
            layout
                .sequence_item()
                .ok_or_else(|| "collection requires sequence storage".to_owned())?
                .clone(),
            vec![key, value],
        )?;
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| {
                storage.insert_sequence_item(index, entry)
            })?;
        Ok(None)
    }
}

impl<C: NativeCallContext> MapRemove<C::Value> for HashAccess<'_, C> {
    type RemoveOutput = Result<Option<DynamicValue>, C::Error>;
    fn remove(&mut self, key: &C::Value, policy: KeyPolicy) -> Self::RemoveOutput {
        hash_policy(policy)?;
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

impl<C: NativeCallContext> MapSearch<C::Value> for HashAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;
    fn contains_key(&self, key: &C::Value, policy: KeyPolicy) -> Self::SearchOutput {
        hash_policy(policy)?;
        self.position(key).map(|(_, present, _)| present)
    }
}

impl<C: NativeCallContext> MapClone<C::Value> for HashAccess<'_, C> {
    type CloneOutput = Result<Option<DynamicValue>, C::Error>;
    fn get_cloned(&self, key: &C::Value, policy: KeyPolicy) -> Self::CloneOutput {
        hash_policy(policy)?;
        let (index, present, layout) = self.position(key)?;
        if !present {
            return Ok(None);
        }
        self.clone_parameter(index, 1, self.schema.parameter_layout(&layout, 1)?)
            .map(Some)
    }
}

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
