//! Sequence search through checked projections and declared equality.
use std::cell::RefCell;

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::SequenceSearch;
use crate::storage::EntrySchema;

struct SearchAccess<'a, C: NativeCallContext> {
    context: RefCell<&'a mut C>,
    owner: &'a C::Value,
    schema: &'a EntrySchema,
}

impl<C: NativeCallContext> SequenceSearch<C::Value> for SearchAccess<'_, C> {
    type SearchOutput = Result<bool, C::Error>;

    fn contains(&self, value: &C::Value) -> Self::SearchOutput {
        let window = self.context.borrow().slice_window(self.owner)?;
        let (length, array) = self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("sequence search requires indexed native storage".into());
            };
            let layout = view.layout()?;
            self.schema.validate(&layout)?;
            Ok((
                view.indexed()?.len(),
                matches!(layout.rils_type(), Type::Array { .. }),
            ))
        })?;
        let (start, end) = window.unwrap_or((0, length));
        for index in start..end {
            let mut context = self.context.borrow_mut();
            let step = if array {
                DynamicPathStep::Field(index)
            } else {
                DynamicPathStep::Index(index)
            };
            let element = context.project(self.owner, step)?;
            if crate::stdlib::comparison::context::test_partial_equal(
                &mut **context,
                &element,
                value,
                false,
            )? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Execute the declared sequence method with context-backed element comparisons.
pub fn search_contains<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    schema: &EntrySchema,
) -> Result<C::Value, C::Error> {
    let [owner, value] = arguments.as_slice() else {
        return Err(String::from("sequence search expects a receiver and a query").into());
    };
    let storage = SearchAccess {
        context: RefCell::new(context),
        owner,
        schema,
    };
    let result = storage.contains(value)?;
    context.publish(DynamicValue::from_rust(
        DynamicLayout::copy_of::<bool>(Type::Bool),
        result,
    )?)
}
