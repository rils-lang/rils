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
        .and_then(|variants| variants.get(index).cloned())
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
    let result = compare_partial(context, left, right)?;
    let layout = context.layout(&Type::Option(Box::new(Type::named("Ordering"))))?;
    let value = match result {
        Some(result) => rils_value::DynamicValue::some(layout, ordering_value(context, result)?)?,
        None => rils_value::DynamicValue::none(layout)?,
    };
    context.publish(value)
}

fn compare_partial<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<Option<Ordering>, C::Error> {
    let required = comparison_instance(context, right, "core::cmp::PartialOrd")?;
    let receiver = context.shared_reference(left)?;
    let argument = context.shared_reference(right)?;
    if let Some(result) =
        context.invoke_trait(&receiver, &required, "partial_cmp", vec![argument])?
    {
        return context.read(&result, |value| {
            let NativeRead::View(view) = value else {
                return Err("PartialOrd::partial_cmp must return Option<Ordering>".into());
            };
            if view.layout()?.rils_type() != &Type::Option(Box::new(Type::named("Ordering"))) {
                return Err("PartialOrd::partial_cmp must return Option<Ordering>".into());
            }
            if !view.option_is_some()? {
                return Ok(None);
            }
            match view.option_item()?.variant_index()? {
                0 => Ok(Some(Ordering::Less)),
                1 => Ok(Some(Ordering::Equal)),
                2 => Ok(Some(Ordering::Greater)),
                _ => Err("PartialOrd::partial_cmp returned an invalid Ordering".into()),
            }
        });
    }
    context.read_pair(left, right, |left, right| {
        if let Some(order) = compare_str_reads(&left, &right)? {
            return Ok(Some(order));
        }
        with_leaf(left, |left| {
            with_leaf(right, |right| {
                crate::native::registry().partial_compare_leaf(left, right)
            })
        })
    })
}

fn compare_str_reads(
    left: &NativeRead<'_>,
    right: &NativeRead<'_>,
) -> Result<Option<Ordering>, String> {
    if left.as_str().is_none() && right.as_str().is_none() {
        return Ok(None);
    }
    crate::stdlib::str_slice::context::with_text(left, |a| {
        crate::stdlib::str_slice::context::with_text(right, |b| a.cmp(b))
    })?
    .map(Some)
}

fn with_leaf<R>(
    read: NativeRead<'_>,
    callback: impl FnOnce(&rils_value::NativeLeafRef<'_>) -> Result<R, String>,
) -> Result<R, String> {
    match read {
        NativeRead::View(view) => callback(&view.leaf()?),
        NativeRead::Leaf(leaf) => callback(&leaf),
        NativeRead::Str(_) => Err("str comparison requires string operand".into()),
        NativeRead::Host(ty) => Err(format!("{ty} has no registered comparison implementation")),
    }
}

/// Apply the declared equality operation, preserving user overrides of `ne`.
pub fn test_partial_equal<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
    negate: bool,
) -> Result<bool, C::Error> {
    let required = comparison_instance(context, right, "core::cmp::PartialEq")?;
    let receiver = context.shared_reference(left)?;
    let argument = context.shared_reference(right)?;
    let method = if negate { "ne" } else { "eq" };
    if let Some(result) = context.invoke_trait(&receiver, &required, method, vec![argument])? {
        return context.read(&result, |value| match value {
            NativeRead::View(view) => view.with_rust::<bool, _>(|value| *value),
            NativeRead::Leaf(leaf) => leaf.with_rust::<bool, _>(|value| *value),
            NativeRead::Str(_) | NativeRead::Host(_) => {
                Err("PartialEq method must return bool".into())
            }
        });
    }
    let result = super::equality::equal(context, left, right)?;
    Ok(if negate { !result } else { result })
}

/// Compare a storage-backed sequence through its declared element equality.
pub fn sequence_eq<C: NativeCallContext>(
    context: &mut C,
    arguments: Vec<C::Value>,
    _schema: &crate::storage::EntrySchema,
) -> Result<C::Value, C::Error> {
    let [left, right] = arguments.as_slice() else {
        return Err(String::from("sequence equality expects two arguments").into());
    };
    let result = super::equality::equal(context, left, right)?;
    context.publish(rils_value::DynamicValue::from_rust(
        rils_value::DynamicLayout::copy_of::<bool>(Type::Bool),
        result,
    )?)
}

macro_rules! equality_method {
    ($name:ident, $negate:expr) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: &[C::Value],
        ) -> Result<C::Value, C::Error> {
            let [left, right] = arguments else {
                return Err(String::from("PartialEq comparison expects two arguments").into());
            };
            let value = test_partial_equal(context, left, right, $negate)?;
            context.publish(rils_value::DynamicValue::from_rust(
                rils_value::DynamicLayout::copy_of::<bool>(Type::Bool),
                value,
            )?)
        }
    };
}
equality_method!(eq, false);
equality_method!(ne, true);

/// Apply an ordering operator to the declared partial comparison.
pub fn test_partial_order<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    operator: rils_syntax::ast::BinaryOp,
    right: &C::Value,
) -> Result<bool, C::Error> {
    use rils_syntax::ast::BinaryOp;
    let method = match operator {
        BinaryOp::Less => "lt",
        BinaryOp::LessEqual => "le",
        BinaryOp::Greater => "gt",
        BinaryOp::GreaterEqual => "ge",
        _ => return Err(String::from("expected a partial ordering operator").into()),
    };
    let required = comparison_instance(context, right, "core::cmp::PartialOrd")?;
    let receiver = context.shared_reference(left)?;
    let argument = context.shared_reference(right)?;
    if let Some(result) = context.invoke_trait(&receiver, &required, method, vec![argument])? {
        return context.read(&result, |value| match value {
            NativeRead::View(view) => view.with_rust::<bool, _>(|value| *value),
            NativeRead::Leaf(leaf) => leaf.with_rust::<bool, _>(|value| *value),
            NativeRead::Str(_) | NativeRead::Host(_) => {
                Err("PartialOrd method must return bool".into())
            }
        });
    }
    let result = compare_partial(context, left, right)?;
    Ok(match operator {
        BinaryOp::Less => result == Some(Ordering::Less),
        BinaryOp::LessEqual => matches!(result, Some(Ordering::Less | Ordering::Equal)),
        BinaryOp::Greater => result == Some(Ordering::Greater),
        BinaryOp::GreaterEqual => matches!(result, Some(Ordering::Greater | Ordering::Equal)),
        _ => return Err(String::from("expected a partial ordering operator").into()),
    })
}

macro_rules! comparison_method {
    ($name:ident, $operator:ident) => {
        pub fn $name<C: NativeCallContext>(
            context: &mut C,
            arguments: &[C::Value],
        ) -> Result<C::Value, C::Error> {
            let [left, right] = arguments else {
                return Err(String::from("PartialOrd comparison expects two arguments").into());
            };
            let value =
                test_partial_order(context, left, rils_syntax::ast::BinaryOp::$operator, right)?;
            context.publish(rils_value::DynamicValue::from_rust(
                rils_value::DynamicLayout::copy_of::<bool>(Type::Bool),
                value,
            )?)
        }
    };
}
comparison_method!(lt, Less);
comparison_method!(le, LessEqual);
comparison_method!(gt, Greater);
comparison_method!(ge, GreaterEqual);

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
    if let Some(result) = context.invoke_trait(
        &receiver,
        &Type::named("core::cmp::Ord"),
        "cmp",
        vec![argument],
    )? {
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
        if let Some(order) = compare_str_reads(&left, &right)? {
            return Ok(order);
        }
        with_leaf(left, |left| {
            with_leaf(right, |right| {
                crate::native::registry()
                    .partial_compare_leaf(left, right)?
                    .ok_or_else(|| "Ord comparison returned an incomparable result".into())
            })
        })
    })
}

fn comparison_instance<C: NativeCallContext>(
    context: &C,
    right: &C::Value,
    name: &str,
) -> Result<Type, C::Error> {
    let rhs = context.read(right, |value| match value {
        NativeRead::View(view) => Ok(view.layout()?.rils_type().clone()),
        NativeRead::Leaf(leaf) => Ok(leaf.rils_type().clone()),
        NativeRead::Str(_) => Ok(Type::Str),
        NativeRead::Host(ty) => Ok(ty),
    })?;
    Ok(Type::Named {
        name: name.into(),
        arguments: vec![rhs],
    })
}

/// Evaluate a declared borrowed comparison without backend-specific value cases.
pub fn test_comparison<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    operator: rils_syntax::ast::BinaryOp,
    right: &C::Value,
) -> Result<bool, C::Error> {
    use rils_syntax::ast::BinaryOp;
    match operator {
        BinaryOp::Equal | BinaryOp::NotEqual => {
            test_partial_equal(context, left, right, operator == BinaryOp::NotEqual)
        }
        _ => test_partial_order(context, left, operator, right),
    }
}

fn check_types<C: NativeCallContext>(
    context: &C,
    left: &C::Value,
    right: &C::Value,
) -> Result<(), C::Error> {
    let read_type = |value: NativeRead<'_>| match value {
        NativeRead::View(view) => Ok(view.layout()?.rils_type().clone()),
        NativeRead::Leaf(leaf) => Ok(leaf.rils_type().clone()),
        NativeRead::Str(_) => Ok(Type::Str),
        NativeRead::Host(ty) => Ok(ty),
    };
    let left_type = context.read(left, read_type)?;
    let right_type = context.read(right, read_type)?;
    let compatible = left_type == right_type
        || matches!(
            (&left_type, &right_type),
            (Type::String, Type::Str) | (Type::Str, Type::String)
        );
    if !compatible {
        return Err(format!("cannot compare {left_type} and {right_type}").into());
    }
    Ok(())
}
