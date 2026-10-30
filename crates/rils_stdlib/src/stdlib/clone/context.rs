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
}

/// Implements the explicit structure-copying function, independent of trait dispatch.
pub fn structural_clone<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [value] = arguments else {
        return Err("clone expects one argument".to_owned().into());
    };
    let receiver = context.shared_reference_once(value)?;
    context.clone_referent(&receiver)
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
            NativeRead::View(view) => matches!(view.layout()?.rils_type(), Type::Reference { .. }),
            NativeRead::Leaf(leaf) => matches!(leaf.rils_type(), Type::Reference { .. }),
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
        NativeRead::Leaf(_) | NativeRead::Host(_) => Ok(ClonePlan::Leaf),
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
                        .and_then(|items| items.get(index))
                        .ok_or("Result has no active variant layout")?
                        .clone();
                    Ok(ClonePlan::Variant(layout, index, item))
                }
                Type::Tuple(_) | Type::Array { .. } => {
                    let fields = layout
                        .record_fields()
                        .ok_or("composition has no field layouts")?
                        .iter()
                        .map(|field| field.layout_handle())
                        .collect();
                    Ok(ClonePlan::Record(layout, fields))
                }
                Type::Named { .. }
                    if layout.record_fields().is_some()
                        || layout.variant_alternatives().is_some() =>
                {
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
    }
}
