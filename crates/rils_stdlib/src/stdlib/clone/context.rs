//! Clone standard compositions through the declared element implementations.

use std::rc::Rc;

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

enum ClonePlan {
    Leaf,
    None(Rc<DynamicLayout>),
    Some(Rc<DynamicLayout>, Rc<DynamicLayout>),
    Variant(Rc<DynamicLayout>, usize, Rc<DynamicLayout>),
    Record(Rc<DynamicLayout>, Vec<Rc<DynamicLayout>>),
    Sequence(
        Rc<DynamicLayout>,
        usize,
        Rc<DynamicLayout>,
        rils_value::SequenceIteratorLease,
    ),
}

/// Context implementation of the standard `Clone::clone` declaration.
pub fn clone<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [value] = arguments else {
        return Err("Clone::clone expects one argument".to_owned().into());
    };
    clone_value(context, value)
}

/// Invoke a projected value's script implementation, or its standard implementation.
pub fn clone_value<C: NativeCallContext>(
    context: &mut C,
    value: &C::Value,
) -> Result<C::Value, C::Error> {
    let receiver = context.shared_reference_once(value)?;
    let is_reference = context.read_once(&receiver, |read| {
        Ok(match read {
            NativeRead::View(view) => {
                matches!(
                    view.layout()?.rils_type(),
                    Type::Reference { mutable: false, .. }
                )
            }
            NativeRead::Leaf(leaf) => {
                matches!(leaf.rils_type(), Type::Reference { mutable: false, .. })
            }
            NativeRead::Str(_) => true,
            NativeRead::Host(_) => false,
        })
    })?;
    if !is_reference
        && let Some(cloned) = context.invoke_trait(
            &receiver,
            &Type::named("core::clone::Clone"),
            "clone",
            Vec::new(),
        )?
    {
        return Ok(cloned);
    }
    let plan = context.read_once(&receiver, |read| match read {
        NativeRead::Leaf(_) | NativeRead::Str(_) | NativeRead::Host(_) => Ok(ClonePlan::Leaf),
        NativeRead::View(view) => {
            let layout = view.layout()?;
            if layout.is_rust_value() {
                return Ok(ClonePlan::Leaf);
            }
            match layout.rils_type() {
                Type::Option(_) => {
                    let item = layout
                        .option_item()
                        .ok_or("Option has no item layout")?
                        .clone();
                    if view.option_is_some()? {
                        Ok(ClonePlan::Some(layout, item))
                    } else {
                        Ok(ClonePlan::None(layout))
                    }
                }
                Type::Result(_, _) => {
                    let index = view.variant_index()?;
                    let item = layout
                        .variant_alternatives()
                        .and_then(|items| items.get(index).cloned())
                        .ok_or("Result has no active variant layout")?
                        .clone();
                    Ok(ClonePlan::Variant(layout, index, item))
                }
                Type::Tuple(_) | Type::Array { .. } => {
                    let fields = (0..layout
                        .field_count()
                        .ok_or("composition has no field layouts")?)
                        .map(|index| layout.field_layout(index))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(ClonePlan::Record(layout, fields))
                }
                Type::Named { .. } if layout.is_sequence() => {
                    let item = layout.sequence_item()?.clone();
                    let len = view.sequence_len()?;
                    let lease = view.sequence_borrows()?.begin_iteration()?;
                    Ok(ClonePlan::Sequence(layout, len, item, lease))
                }
                Type::Named { .. } if layout.is_variant() && layout.is_copy() => {
                    let index = view.variant_index()?;
                    let item = layout
                        .variant_alternatives()
                        .and_then(|items| items.get(index).cloned())
                        .ok_or("variant has no active alternative layout")?
                        .clone();
                    Ok(ClonePlan::Variant(layout, index, item))
                }
                Type::Named { .. } if layout.record_fields().is_some() || layout.is_variant() => {
                    Err(format!(
                        "{} has no declared Clone implementation",
                        layout.rils_type()
                    ))
                }
                _ => Ok(ClonePlan::Leaf),
            }
        }
    })?;
    match plan {
        ClonePlan::Leaf => context.clone_referent(&receiver),
        ClonePlan::None(layout) => context.publish(DynamicValue::none(layout)?),
        ClonePlan::Some(layout, item) => {
            let child = context.project(&receiver, DynamicPathStep::Some)?;
            let cloned = clone_value(context, &child)?;
            let cloned = context.encode_owned(cloned, item)?;
            context.publish(DynamicValue::some(layout, cloned)?)
        }
        ClonePlan::Variant(layout, index, item) => {
            let child = context.project(&receiver, DynamicPathStep::Variant(index))?;
            let cloned = clone_value(context, &child)?;
            let cloned = context.encode_owned(cloned, item)?;
            context.publish(DynamicValue::variant(layout, index, cloned)?)
        }
        ClonePlan::Record(layout, fields) => {
            let mut result = Vec::with_capacity(fields.len());
            for (index, field) in fields.into_iter().enumerate() {
                let child = context.project(&receiver, DynamicPathStep::Field(index))?;
                let cloned = clone_value(context, &child)?;
                result.push(context.encode_owned(cloned, field)?);
            }
            context.publish(DynamicValue::record(layout, result)?)
        }
        ClonePlan::Sequence(layout, len, item, _lease) => {
            let mut result = Vec::with_capacity(len);
            for index in 0..len {
                let child = context.project(&receiver, DynamicPathStep::Index(index))?;
                let cloned = clone_value(context, &child)?;
                result.push(context.encode_owned(cloned, item.clone())?);
            }
            context.publish(DynamicValue::sequence(layout, result)?)
        }
    }
}
