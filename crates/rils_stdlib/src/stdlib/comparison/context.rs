//! Comparison through the caller's declaration and scoped-reference services.

use rils_native::{NativeCallContext, NativeRead};
use rils_syntax::Type;
use std::cmp::Ordering;

/// Context bridge for the standard-library `Ord::cmp` declaration.
pub fn cmp<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [left, right] = arguments else {
        return Err(String::from("Ord::cmp expects two arguments").into());
    };
    let result = compare(context, left, right)?;
    let value = ordering_value(context, result)?;
    context.publish(value)
}

fn ordering_value<C: NativeCallContext>(
    context: &C,
    result: Ordering,
) -> Result<rils_value::DynamicValue, C::Error> {
    let index = match result {
        Ordering::Less => 0,
        Ordering::Equal => 1,
        Ordering::Greater => 2,
    };
    let layout = context.layout(&Type::named("Ordering"))?;
    let payload = layout
        .variant_alternatives()
        .and_then(|variants| variants.get(index))
        .ok_or("Ordering has no matching variant".to_owned())?
        .clone();
    let payload = rils_value::DynamicValue::from_rust(payload, ())?;
    Ok(rils_value::DynamicValue::variant(layout, index, payload)?)
}

/// Context bridge for the standard-library `PartialOrd::partial_cmp` declaration.
pub fn partial_cmp<C: NativeCallContext>(
    context: &mut C,
    arguments: &[C::Value],
) -> Result<C::Value, C::Error> {
    let [left, right] = arguments else {
        return Err(String::from("PartialOrd::partial_cmp expects two arguments").into());
    };
    check_types(context, left, right)?;
    let receiver = context.shared_reference(left)?;
    let argument = context.shared_reference(right)?;
    if let Some(result) = context.invoke_trait(
        &receiver,
        "core::cmp::PartialOrd",
        "partial_cmp",
        vec![argument],
    )? {
        context.read(&result, |value| {
            let NativeRead::View(view) = value else {
                return Err("PartialOrd::partial_cmp must return Option<Ordering>".into());
            };
            if view.layout()?.rils_type() != &Type::Option(Box::new(Type::named("Ordering"))) {
                return Err("PartialOrd::partial_cmp must return Option<Ordering>".into());
            }
            if view.option_is_some()? {
                let item = view.option_item()?;
                if item.variant_index()? > 2 {
                    return Err("PartialOrd::partial_cmp returned an invalid Ordering".into());
                }
            }
            Ok(())
        })?;
        return Ok(result);
    }
    let result = context.read_pair(left, right, |left, right| {
        with_leaf(left, |left| {
            with_leaf(right, |right| {
                crate::native::registry().partial_compare_leaf(left, right)
            })
        })
    })?;
    let layout = context.layout(&Type::Option(Box::new(Type::named("Ordering"))))?;
    let value = match result {
        Some(result) => rils_value::DynamicValue::some(layout, ordering_value(context, result)?)?,
        None => rils_value::DynamicValue::none(layout)?,
    };
    context.publish(value)
}

fn with_leaf<R>(
    read: NativeRead<'_>,
    callback: impl FnOnce(&rils_value::NativeLeafRef<'_>) -> Result<R, String>,
) -> Result<R, String> {
    match read {
        NativeRead::View(view) => callback(&view.leaf()?),
        NativeRead::Leaf(leaf) => callback(&leaf),
        NativeRead::Host(ty) => Err(format!("{ty} has no registered comparison implementation")),
    }
}

/// Compare borrowed values using a script trait implementation when present.
/// Native leaf operations are supplied by the standard-library registration table.
pub fn compare<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<Ordering, C::Error> {
    check_types(context, left, right)?;
    let receiver = context.shared_reference(left)?;
    let argument = context.shared_reference(right)?;
    if let Some(result) =
        context.invoke_trait(&receiver, "core::cmp::Ord", "cmp", vec![argument])?
    {
        return context.read(&result, |value| {
            let NativeRead::View(view) = value else {
                return Err("Ord::cmp must return Ordering".into());
            };
            if view.layout()?.rils_type() != &Type::named("Ordering") {
                return Err("Ord::cmp must return Ordering".into());
            }
            match view.variant_index()? {
                0 => Ok(Ordering::Less),
                1 => Ok(Ordering::Equal),
                2 => Ok(Ordering::Greater),
                _ => Err("Ord::cmp returned an invalid Ordering variant".into()),
            }
        });
    }

    context.read_pair(left, right, |left, right| {
        with_leaf(left, |left| {
            with_leaf(right, |right| {
                crate::native::registry()
                    .partial_compare_leaf(left, right)?
                    .ok_or_else(|| "Ord comparison returned an incomparable result".into())
            })
        })
    })
}

fn check_types<C: NativeCallContext>(
    context: &C,
    left: &C::Value,
    right: &C::Value,
) -> Result<(), C::Error> {
    let read_type = |value: NativeRead<'_>| match value {
        NativeRead::View(view) => Ok(view.layout()?.rils_type().clone()),
        NativeRead::Leaf(leaf) => Ok(leaf.rils_type().clone()),
        NativeRead::Host(ty) => Ok(ty),
    };
    let left_type = context.read(left, read_type)?;
    let right_type = context.read(right, read_type)?;
    if left_type != right_type {
        return Err(format!("cannot compare {left_type} and {right_type}").into());
    }
    Ok(())
}
