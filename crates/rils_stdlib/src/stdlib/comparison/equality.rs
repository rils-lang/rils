//! Traverse checked native projections and dispatch each child through PartialEq.
use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicPathStep, DynamicValueRef};

enum Comparison {
    Result(bool),
    Children(Vec<DynamicPathStep>),
}

pub(super) fn equal<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<bool, C::Error> {
    let comparison = context.read_pair(left, right, plan)?;
    match comparison {
        Comparison::Result(value) => Ok(value),
        Comparison::Children(children) => {
            for step in children {
                let left_child = context.project(left, step)?;
                let right_child = context.project(right, step)?;
                if !super::context::test_partial_equal(context, &left_child, &right_child, false)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

fn plan(left: NativeRead<'_>, right: NativeRead<'_>) -> Result<Comparison, String> {
    match (left, right) {
        (NativeRead::View(left), NativeRead::View(right)) => plan_views(&left, &right),
        (NativeRead::Leaf(left), NativeRead::Leaf(right)) => crate::native::registry()
            .equal_leaf(&left, &right)
            .map(Comparison::Result),
        (NativeRead::View(view), NativeRead::Leaf(leaf))
        | (NativeRead::Leaf(leaf), NativeRead::View(view)) => {
            if !view.layout()?.is_rust_value() {
                return Ok(Comparison::Result(false));
            }
            crate::native::registry()
                .equal_leaf(&view.leaf()?, &leaf)
                .map(Comparison::Result)
        }
        (NativeRead::Host(_), _) | (_, NativeRead::Host(_)) => Ok(Comparison::Result(false)),
    }
}

fn plan_views(
    left: &DynamicValueRef<'_>,
    right: &DynamicValueRef<'_>,
) -> Result<Comparison, String> {
    let left_layout = left.layout()?;
    let right_layout = right.layout()?;
    if left_layout.rils_type() != right_layout.rils_type() {
        return Ok(Comparison::Result(false));
    }
    // The declaration-owned view registry decides whether this layout has a
    // sequence equality operation; projection releases storage before callbacks.
    if let Some(result) = crate::native::registry().equal_view(left, right, |_, _| Ok(true)) {
        if !result? {
            return Ok(Comparison::Result(false));
        }
        let indexed = left.indexed()?;
        return Ok(Comparison::Children(
            (0..indexed.len()).map(DynamicPathStep::Index).collect(),
        ));
    }
    if left_layout.is_rust_value() && right_layout.is_rust_value() {
        return crate::native::registry()
            .equal_leaf(&left.leaf()?, &right.leaf()?)
            .map(Comparison::Result);
    }
    if !left_layout.compatible_with(&right_layout) {
        return Ok(Comparison::Result(false));
    }
    if left_layout.option_item().is_some() {
        return match (left.option_is_some()?, right.option_is_some()?) {
            (false, false) => Ok(Comparison::Result(true)),
            (true, true) => Ok(Comparison::Children(vec![DynamicPathStep::Some])),
            _ => Ok(Comparison::Result(false)),
        };
    }
    if left_layout.variant_alternatives().is_some() {
        let index = left.variant_index()?;
        return if index == right.variant_index()? {
            Ok(Comparison::Children(vec![DynamicPathStep::Variant(index)]))
        } else {
            Ok(Comparison::Result(false))
        };
    }
    if let Some(fields) = left_layout.record_fields() {
        return Ok(Comparison::Children(
            (0..fields.len()).map(DynamicPathStep::Field).collect(),
        ));
    }
    Err(format!(
        "{} has no declared equality implementation",
        left_layout.rils_type()
    ))
}
