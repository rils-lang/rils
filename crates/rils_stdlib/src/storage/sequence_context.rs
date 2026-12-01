//! Sequence operations that need a checked lexical owner for trait callbacks.

use std::cell::RefCell;

use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::{EntrySchema, SequenceClone};

struct CloningAccess<'a, C: NativeCallContext> {
    context: RefCell<&'a mut C>,
    owner: &'a C::Value,
    schema: &'a EntrySchema,
}

impl<C: NativeCallContext> CloningAccess<'_, C> {
    fn boundary(&self, last: bool) -> Result<Option<DynamicValue>, C::Error> {
        let (length, item, _lease) = self.context.borrow().read(self.owner, |read| {
            let NativeRead::View(view) = read else {
                return Err("sequence clone requires native storage".into());
            };
            let layout = view.layout()?;
            self.schema.validate(&layout)?;
            Ok((
                view.sequence_len()?,
                self.schema.parameter_layout(&layout, 0)?,
                view.sequence_borrows()?.begin_iteration()?,
            ))
        })?;
        if length == 0 {
            return Ok(None);
        }
        let context = self.context.borrow();
        let mut value = context.project(
            self.owner,
            DynamicPathStep::Index(if last { length - 1 } else { 0 }),
        )?;
        for step in self.schema.parameter_path(0)? {
            value = context.project(&value, step)?;
        }
        drop(context);
        let mut context = self.context.borrow_mut();
        let cloned = crate::stdlib::clone::context::clone_value(&mut **context, &value)?;
        context.encode_owned(cloned, item).map(Some)
    }
}

impl<C: NativeCallContext> SequenceClone for CloningAccess<'_, C> {
    type CloneOutput = Result<Option<DynamicValue>, C::Error>;

    fn front_cloned(&self) -> Self::CloneOutput {
        self.boundary(false)
    }

    fn back_cloned(&self) -> Self::CloneOutput {
        self.boundary(true)
    }
}

fn publish_option<C: NativeCallContext>(
    context: &C,
    owner: &C::Value,
    schema: &EntrySchema,
    value: Option<DynamicValue>,
) -> Result<C::Value, C::Error> {
    let item = context.read(owner, |read| match read {
        NativeRead::View(view) => schema.parameter_layout(view.layout()?.as_ref(), 0),
        _ => Err("sequence clone requires native storage".into()),
    })?;
    let layout = DynamicLayout::option(item)?;
    let output = match value {
        Some(value) => DynamicValue::some(layout, value)?,
        None => DynamicValue::none(layout)?,
    };
    context.publish(output)
}

macro_rules! deque_boundary {
    ($name:ident, $method:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: Vec<C::Value>,
            schema: &EntrySchema,
        ) -> Result<C::Value, C::Error> {
            let [owner]: [C::Value; 1] = arguments
                .try_into()
                .map_err(|_| String::from("sequence clone expects one receiver"))?;
            let storage = CloningAccess {
                context: RefCell::new(&mut *context),
                owner: &owner,
                schema,
            };
            let output = crate::stdlib::collections::VecDeque::<C::Value, _>::with_storage(storage)
                .$method()?;
            publish_option(context, &owner, schema, output)
        }
    };
}

deque_boundary!(deque_front_cloned, front_cloned);
deque_boundary!(deque_back_cloned, back_cloned);
