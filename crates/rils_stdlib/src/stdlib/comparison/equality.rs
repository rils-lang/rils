//! Traverse checked native projections and dispatch each child through PartialEq.
use rils_native::{NativeCallContext, NativeRead};
use rils_value::{DynamicPathStep, DynamicValueRef, NativeLeafRef};

type LeafEquality = fn(&NativeLeafRef<'_>, &NativeLeafRef<'_>) -> Result<bool, String>;

fn equal_leaf(left: &NativeLeafRef<'_>, right: &NativeLeafRef<'_>) -> Result<bool, String> {
    crate::native::registry().equal_leaf(left, right)
}

/// Compare physical storage without script callbacks. The caller supplies the
/// equality policy for execution-owned leaves, such as reference handles.
/// Script expressions use `context::test_partial_equal` to dispatch user traits.
pub fn equal_storage(
    left: NativeRead<'_>,
    right: NativeRead<'_>,
    leaves: LeafEquality,
) -> Result<bool, String> {
    match (left, right) {
        (NativeRead::View(left), NativeRead::View(right)) => {
            if is_unordered_hash_collection(&left, &right)? {
                return equal_unordered_storage(&left, &right, leaves);
            }
            match plan_views(&left, &right, leaves)? {
                Comparison::Result(value) => Ok(value),
                Comparison::Children(children) => {
                    for step in children {
                        if !equal_storage(
                            NativeRead::View(left.project(step)?),
                            NativeRead::View(right.project(step)?),
                            leaves,
                        )? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
            }
        }
        (left, right) => match plan(left, right, leaves)? {
            Comparison::Result(value) => Ok(value),
            Comparison::Children(_) => unreachable!("only composed views have children"),
        },
    }
}

fn is_unordered_hash_collection(
    left: &DynamicValueRef<'_>,
    right: &DynamicValueRef<'_>,
) -> Result<bool, String> {
    let left_layout = left.layout()?;
    let right_layout = right.layout()?;
    if left_layout.rils_type() != right_layout.rils_type() || !left_layout.is_sequence() {
        return Ok(false);
    }
    Ok(matches!(
        left_layout.rils_type(),
        rils_syntax::Type::Named { name, arguments }
            if (name == "HashMap" && arguments.len() == 2)
                || (name == "HashSet" && arguments.len() == 1)
    ))
}

fn equal_unordered_storage(
    left: &DynamicValueRef<'_>,
    right: &DynamicValueRef<'_>,
    leaves: LeafEquality,
) -> Result<bool, String> {
    let len = left.sequence_len()?;
    if len != right.sequence_len()? {
        return Ok(false);
    }
    let mut matched = vec![false; len];
    for left_index in 0..len {
        let left_item = left.sequence_item(left_index)?;
        let mut found = false;
        for (right_index, slot_used) in matched.iter_mut().enumerate() {
            if *slot_used {
                continue;
            }
            if equal_storage(
                NativeRead::View(left_item.clone()),
                NativeRead::View(right.sequence_item(right_index)?),
                leaves,
            )? {
                *slot_used = true;
                found = true;
                break;
            }
        }
        if !found {
            return Ok(false);
        }
    }
    Ok(true)
}

enum Comparison {
    Result(bool),
    Children(Vec<DynamicPathStep>),
}

pub(super) fn equal<C: NativeCallContext>(
    context: &mut C,
    left: &C::Value,
    right: &C::Value,
) -> Result<bool, C::Error> {
    let hash_kind = context.read_pair(left, right, |left, right| {
        if let (NativeRead::View(left), NativeRead::View(right)) = (left, right) {
            let left_layout = left.layout()?;
            let right_layout = right.layout()?;
            if left_layout.rils_type() == right_layout.rils_type() && left_layout.is_sequence() {
                if let rils_syntax::Type::Named { name, arguments } = left_layout.rils_type() {
                    if name == "HashMap" && arguments.len() == 2 {
                        return Ok(Some(true));
                    }
                    if name == "HashSet" && arguments.len() == 1 {
                        return Ok(Some(false));
                    }
                }
            }
        }
        Ok(None)
    })?;
    if let Some(is_map) = hash_kind {
        return if is_map {
            crate::storage::hashed::map_equal_values(context, left, right)
        } else {
            crate::storage::hashed::set_equal_values(context, left, right)
        };
    }
    let compare_as_slices = context.is_slice(left) && context.is_slice(right);
    let left_window = if compare_as_slices {
        context.slice_window(left)?
    } else {
        None
    };
    let right_window = if compare_as_slices {
        context.slice_window(right)?
    } else {
        None
    };
    let comparison = context.read_pair(left, right, |left, right| {
        if compare_as_slices
            && let (NativeRead::View(left), NativeRead::View(right)) = (&left, &right)
        {
            return plan_slice_views(left, right, left_window, right_window);
        }
        plan(left, right, equal_leaf).map(ComparisonPairs::from)
    })?;
    match comparison {
        ComparisonPairs::Result(value) => Ok(value),
        ComparisonPairs::Children(children) => {
            for (left_step, right_step) in children {
                let left_child = context.project(left, left_step)?;
                let right_child = context.project(right, right_step)?;
                if !super::context::test_partial_equal(context, &left_child, &right_child, false)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

enum ComparisonPairs {
    Result(bool),
    Children(Vec<(DynamicPathStep, DynamicPathStep)>),
}

impl From<Comparison> for ComparisonPairs {
    fn from(comparison: Comparison) -> Self {
        match comparison {
            Comparison::Result(value) => Self::Result(value),
            Comparison::Children(steps) => {
                Self::Children(steps.into_iter().map(|step| (step, step)).collect())
            }
        }
    }
}

fn plan(
    left: NativeRead<'_>,
    right: NativeRead<'_>,
    leaves: LeafEquality,
) -> Result<Comparison, String> {
    match (left, right) {
        (NativeRead::View(left), NativeRead::View(right)) => plan_views(&left, &right, leaves),
        (NativeRead::Leaf(left), NativeRead::Leaf(right)) => {
            leaves(&left, &right).map(Comparison::Result)
        }
        (NativeRead::View(view), NativeRead::Leaf(leaf))
        | (NativeRead::Leaf(leaf), NativeRead::View(view)) => {
            if !view.layout()?.is_rust_value() {
                return Ok(Comparison::Result(false));
            }
            leaves(&view.leaf()?, &leaf).map(Comparison::Result)
        }
        (NativeRead::Str(left), NativeRead::Str(right)) => Ok(Comparison::Result(left == right)),
        (NativeRead::Str(text), other) | (other, NativeRead::Str(text)) => {
            let equal = crate::stdlib::str_slice::context::with_text(&other, |other| text == other)
                .unwrap_or(false);
            Ok(Comparison::Result(equal))
        }
        (NativeRead::Host(_), _) | (_, NativeRead::Host(_)) => Ok(Comparison::Result(false)),
    }
}

fn plan_slice_views(
    left: &DynamicValueRef<'_>,
    right: &DynamicValueRef<'_>,
    left_window: Option<(usize, usize)>,
    right_window: Option<(usize, usize)>,
) -> Result<ComparisonPairs, String> {
    let left_indexed = left.indexed()?;
    let right_indexed = right.indexed()?;
    let (left_start, left_end) = left_window.unwrap_or((0, left_indexed.len()));
    let (right_start, right_end) = right_window.unwrap_or((0, right_indexed.len()));
    let len = left_end - left_start;
    if len != right_end - right_start {
        return Ok(ComparisonPairs::Result(false));
    }
    let left_seq = left.layout()?.is_sequence();
    let right_seq = right.layout()?.is_sequence();
    Ok(ComparisonPairs::Children(
        (0..len)
            .map(|i| {
                (
                    if left_seq {
                        DynamicPathStep::Index(left_start + i)
                    } else {
                        DynamicPathStep::Field(left_start + i)
                    },
                    if right_seq {
                        DynamicPathStep::Index(right_start + i)
                    } else {
                        DynamicPathStep::Field(right_start + i)
                    },
                )
            })
            .collect(),
    ))
}

fn plan_views(
    left: &DynamicValueRef<'_>,
    right: &DynamicValueRef<'_>,
    leaves: LeafEquality,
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
        return leaves(&left.leaf()?, &right.leaf()?).map(Comparison::Result);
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
    if left_layout.is_variant() {
        let index = left.variant_index()?;
        return if index == right.variant_index()? {
            Ok(Comparison::Children(vec![DynamicPathStep::Variant(index)]))
        } else {
            Ok(Comparison::Result(false))
        };
    }
    if let Some(count) = left_layout.field_count() {
        return Ok(Comparison::Children(
            (0..count).map(DynamicPathStep::Field).collect(),
        ));
    }
    Err(format!(
        "{} has no declared equality implementation",
        left_layout.rils_type()
    ))
}
