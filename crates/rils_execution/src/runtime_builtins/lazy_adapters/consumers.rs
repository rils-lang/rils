//! Native consuming `Iterator` defaults (`min`, `max`) with callback-aware ordering.

use std::cmp::Ordering;

use crate::{
    Type, Value,
    runtime_builtins::{NativeCallError, NativeCallbacks, NativeOwnedContext, context_call},
    value::storage::PreparedOption,
};

use super::classify_source;

pub fn is_iterator_consumer_symbol(symbol: &str) -> bool {
    matches!(symbol, "Iterator::min" | "Iterator::max")
}

/// Evaluates `Iterator::min` or `Iterator::max` on any iterator (native cursor, `Range`,
/// or user `impl Iterator`), using `Ord::cmp` and Rust std tie-breaking:
/// - `min` returns the first minimum element (`cand < best`)
/// - `max` returns the last maximum element (`cand >= best`)
pub fn eval_iterator_consumer<E>(
    symbol: &str,
    arguments: Vec<Value>,
    declarations: &NativeOwnedContext,
    expected: Option<&Type>,
    script_next_fn: Option<Value>,
    callbacks: &mut impl NativeCallbacks<E>,
) -> Result<Value, NativeCallError<E>> {
    let is_max = match symbol {
        "Iterator::min" => false,
        "Iterator::max" => true,
        _ => {
            return Err(NativeCallError::Bridge(format!(
                "unknown iterator consumer `{symbol}`"
            )));
        }
    };
    let [source_val]: [Value; 1] = arguments
        .try_into()
        .map_err(|_| NativeCallError::Bridge(format!("`{symbol}` expects 1 receiver argument")))?;
    let source_ty = Type::of_value(&source_val);
    let (source_item_ty, mut source) =
        classify_source(source_val, source_ty.as_ref(), script_next_fn)
            .map_err(NativeCallError::Bridge)?;

    let mut best = match source.next_value(declarations, callbacks)? {
        Some(first) => first,
        None => {
            let item_ty = expected_option_item(expected)
                .or(source_item_ty)
                .ok_or_else(|| {
                    NativeCallError::Bridge(format!("could not resolve item type for `{symbol}`"))
                })?;
            let option_ty = Type::Option(Box::new(item_ty));
            let output = PreparedOption::new(&declarations.storage(), &option_ty, None)
                .map_err(NativeCallError::Bridge)?;
            return output.construct(None).map_err(NativeCallError::Bridge);
        }
    };

    while let Some(candidate) = source.next_value(declarations, callbacks)? {
        let ordering =
            context_call::compare_with_callbacks(&candidate, &best, declarations, callbacks)?;
        let replace = if is_max {
            ordering != Ordering::Less
        } else {
            ordering == Ordering::Less
        };
        if replace {
            best = candidate;
        }
    }

    let item_ty = expected_option_item(expected)
        .or(source_item_ty)
        .or_else(|| Type::of_value(&best))
        .ok_or_else(|| {
            NativeCallError::Bridge(format!("could not resolve item type for `{symbol}`"))
        })?;
    let option_ty = Type::Option(Box::new(item_ty));
    let output = PreparedOption::new(&declarations.storage(), &option_ty, Some(&best))
        .map_err(NativeCallError::Bridge)?;
    output
        .construct(Some(best))
        .map_err(NativeCallError::Bridge)
}

fn expected_option_item(expected: Option<&Type>) -> Option<Type> {
    match expected? {
        Type::Option(inner) if inner.is_concrete_type() => Some(inner.as_ref().clone()),
        _ => None,
    }
}
