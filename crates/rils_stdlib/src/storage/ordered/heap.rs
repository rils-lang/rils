//! Heap paths are computed through callbacks before any structural mutation.
use super::*;
use crate::storage::{SequenceClone, SequenceHeap};

impl<C: NativeCallContext> OrderedAccess<'_, C> {
    fn compare_indices(&self, left: usize, right: usize) -> Result<Ordering, C::Error> {
        let left = self.parameter(left, 0)?;
        let right = self.parameter(right, 0)?;
        crate::stdlib::comparison::context::compare(&mut **self.context.borrow_mut(), &left, &right)
    }
}

impl<C: NativeCallContext> SequenceHeap<C::Value> for OrderedAccess<'_, C> {
    type WriteOutput = Result<(), C::Error>;
    type PopOutput = Result<Option<DynamicValue>, C::Error>;

    fn push(&mut self, value: C::Value) -> Self::WriteOutput {
        let (length, layout) = self.sequence()?;
        let mut index = length;
        let mut path = Vec::new();
        while index > 0 {
            let parent = (index - 1) / 2;
            let parent_value = self.parameter(parent, 0)?;
            let order = crate::stdlib::comparison::context::compare(
                &mut **self.context.borrow_mut(),
                &value,
                &parent_value,
            )?;
            if order != Ordering::Greater {
                break;
            }
            path.push(parent);
            index = parent;
        }
        let element = self
            .context
            .borrow_mut()
            .encode_owned(value, self.schema.parameter_layout(&layout, 0)?)?;
        let entry = self.schema.build_entry(
            layout
                .sequence_item()
                .ok_or_else(|| String::from("heap requires sequence storage"))?
                .clone(),
            vec![element],
        )?;
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| {
                storage.sequence_borrows()?.check_structural_mutation()?;
                storage.push_sequence_item(entry)?;
                let mut child = length;
                for parent in path {
                    storage.swap_sequence_items(child, parent)?;
                    child = parent;
                }
                Ok(())
            })
    }

    fn pop(&mut self) -> Self::PopOutput {
        let (length, _) = self.sequence()?;
        if length == 0 {
            return Ok(None);
        }
        let mut path = Vec::new();
        let mut index = 0;
        let remaining = length - 1;
        if remaining > 0 {
            let replacement = self.parameter(remaining, 0)?;
            while index * 2 + 1 < remaining {
                let left = index * 2 + 1;
                let right = left + 1;
                let child = if right < remaining
                    && self.compare_indices(right, left)? == Ordering::Greater
                {
                    right
                } else {
                    left
                };
                let child_value = self.parameter(child, 0)?;
                if crate::stdlib::comparison::context::compare(
                    &mut **self.context.borrow_mut(),
                    &child_value,
                    &replacement,
                )? != Ordering::Greater
                {
                    break;
                }
                path.push(child);
                index = child;
            }
        }
        self.context
            .borrow()
            .with_storage_mut(self.owner, |mut storage| {
                storage.sequence_borrows()?.check_structural_mutation()?;
                if remaining > 0 {
                    storage.swap_sequence_items(0, remaining)?;
                }
                let value = storage.take_sequence_item(remaining)?;
                let mut parent = 0;
                for child in path {
                    storage.swap_sequence_items(parent, child)?;
                    parent = child;
                }
                Ok(Some(value))
            })
    }
}

impl<C: NativeCallContext> SequenceClone for OrderedAccess<'_, C> {
    type CloneOutput = Result<Option<DynamicValue>, C::Error>;
    fn front_cloned(&self) -> Self::CloneOutput {
        let (length, layout) = self.sequence()?;
        if length == 0 {
            return Ok(None);
        }
        self.clone_parameter(0, 0, self.schema.parameter_layout(&layout, 0)?)
            .map(Some)
    }
    fn back_cloned(&self) -> Self::CloneOutput {
        let (length, layout) = self.sequence()?;
        if length == 0 {
            return Ok(None);
        }
        self.clone_parameter(length - 1, 0, self.schema.parameter_layout(&layout, 0)?)
            .map(Some)
    }
}

pub(super) fn publish_option<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    value: Option<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let item = context.read(owner, |read| match read {
        NativeRead::View(view) => schema.parameter_layout(view.layout()?.as_ref(), 0),
        _ => Err("heap requires native sequence storage".into()),
    })?;
    let layout = DynamicLayout::option(item)?;
    let result = match value {
        Some(value) => DynamicValue::some(layout, value)?,
        None => DynamicValue::none(layout)?,
    };
    context.publish(result)
}

pub fn heap_push<C: NativeCallContext>(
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
        context: Rc::new(RefCell::new(&mut *context)),
        owner: &owner,
        schema,
    };
    crate::stdlib::collections::BinaryHeap::<C::Value, _>::with_storage(storage).push(value)?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<()>(rils_syntax::Type::Unit),
        (),
    )?)
}

pub fn heap_pop<C: NativeCallContext>(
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
        crate::stdlib::collections::BinaryHeap::<C::Value, _>::with_storage(storage).pop()?;
    publish_option(context, &owner, schema, result)
}

pub fn heap_peek_cloned<C: NativeCallContext>(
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
    let result = crate::stdlib::collections::BinaryHeap::<C::Value, _>::with_storage(storage)
        .peek_cloned()?;
    publish_option(context, &owner, schema, result)
}
