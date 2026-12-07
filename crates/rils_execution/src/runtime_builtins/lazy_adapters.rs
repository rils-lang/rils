//! Native lazy adapter constructors and callback-aware cursor advancement.
use std::{cell::RefCell, rc::Rc};

use crate::value::callable::CallableKind;

use crate::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{NativeCallError, NativeCallbacks, NativeOwnedContext},
    types::IntegerType,
    value::{
        LazyAdapter, LazyKind, LazySource, NativeCursor, NativeObject, storage::PreparedOption,
    },
};

pub fn is_lazy_adapter_symbol(symbol: &str) -> bool {
    matches!(
        symbol,
        "Iterator::take"
            | "Iterator::skip"
            | "Iterator::enumerate"
            | "Iterator::map"
            | "Iterator::filter"
            | "Iterator::filter_map"
    )
}

pub fn is_cursor_next_symbol(symbol: &str) -> bool {
    symbol.ends_with("::next")
}

/// Returns `true` when `arguments[0]` is a mutable reference to a `NativeCursor` backed by a
/// lazy adapter (requiring re-entrant callback context to advance).
pub fn is_lazy_cursor_next_call(symbol: &str, arguments: &[Value]) -> bool {
    if !is_cursor_next_symbol(symbol) || arguments.len() != 1 {
        return false;
    }
    extract_cursor_object(&arguments[0])
        .ok()
        .flatten()
        .is_some_and(|object| {
            object
                .with::<NativeCursor, _>(NativeCursor::is_lazy)
                .unwrap_or(false)
        })
}

/// Advances a `NativeCursor` (lazy or eager) with full re-entrant callback support.
pub fn advance_cursor_next<E>(
    arguments: &[Value],
    declarations: &NativeOwnedContext,
    callbacks: &mut impl NativeCallbacks<E>,
) -> Result<Value, NativeCallError<E>> {
    let [receiver] = arguments else {
        return Err(NativeCallError::Bridge(
            "Iterator::next expects 1 receiver argument".into(),
        ));
    };
    let reference = receiver.as_reference().ok_or_else(|| {
        NativeCallError::Bridge("Iterator::next requires a mutable reference".into())
    })?;
    if !reference.mutable {
        return Err(NativeCallError::Bridge(
            "Iterator::next requires a mutable reference".into(),
        ));
    }
    let object = extract_cursor_object(receiver)
        .map_err(NativeCallError::Bridge)?
        .ok_or_else(|| NativeCallError::Bridge("Iterator::next receiver is not a cursor".into()))?;
    let mut out = None;
    object
        .with_mut::<NativeCursor, _>(|cursor| {
            out = Some(cursor.next_option_with_callbacks(declarations, callbacks));
        })
        .map_err(NativeCallError::Bridge)?;
    out.expect("cursor callback executed")
}

fn extract_cursor_object(receiver: &Value) -> Result<Option<NativeObject>, String> {
    let Some(reference) = receiver.as_reference() else {
        return Ok(None);
    };
    Ok(reference
        .native_object()?
        .filter(|object| object.with::<NativeCursor, _>(|_| ()).is_ok()))
}

/// Constructs a lazy `Iter<T>` for `Iterator::{take, skip, enumerate, map, filter, filter_map}`.
pub fn construct_lazy_adapter(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    script_next_fn: Option<Value>,
) -> Result<Value, String> {
    let mut args = arguments.into_iter();
    let source_val = args
        .next()
        .ok_or_else(|| format!("native method `{symbol}` requires a receiver"))?;
    let source_ty = Type::of_value(&source_val);

    let (source_item_ty, lazy_source) =
        classify_source(source_val, source_ty.as_ref(), script_next_fn)?;

    let (kind, item_ty) = match symbol {
        "Iterator::take" | "Iterator::skip" => {
            let count_val = args
                .next()
                .ok_or_else(|| format!("native method `{symbol}` expects 2 arguments"))?;
            if args.next().is_some() {
                return Err(format!("native method `{symbol}` expects 2 arguments"));
            }
            let count = count_val
                .get_cloned::<usize>()
                .map_err(|_| format!("`{symbol}` count must be usize"))?;
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .ok_or_else(|| format!("could not resolve item type for `{symbol}`"))?;
            let kind = if symbol == "Iterator::take" {
                LazyKind::Take { remaining: count }
            } else {
                LazyKind::Skip { remaining: count }
            };
            (kind, item_ty)
        }
        "Iterator::enumerate" => {
            if args.next().is_some() {
                return Err("native method `Iterator::enumerate` expects 1 argument".into());
            }
            let item_ty = expected_iter_item(expected)
                .or_else(|| {
                    source_item_ty
                        .map(|item| Type::Tuple(vec![Type::Integer(IntegerType::Usize), item]))
                })
                .ok_or("could not resolve item type for `Iterator::enumerate`")?;
            (LazyKind::Enumerate { index: 0 }, item_ty)
        }
        "Iterator::map" => {
            let func = args
                .next()
                .ok_or("native method `Iterator::map` expects 2 arguments")?;
            if args.next().is_some() {
                return Err("native method `Iterator::map` expects 2 arguments".into());
            }
            check_fn_mut(&func, symbol)?;
            let item_ty = expected_iter_item(expected)
                .or_else(|| match Type::of_value(&func) {
                    Some(Type::Function { return_type, .. }) if return_type.is_concrete_type() => {
                        Some(*return_type)
                    }
                    _ => None,
                })
                .ok_or("could not resolve output item type for `Iterator::map`")?;
            (LazyKind::Map { func }, item_ty)
        }
        "Iterator::filter" => {
            let func = args
                .next()
                .ok_or("native method `Iterator::filter` expects 2 arguments")?;
            if args.next().is_some() {
                return Err("native method `Iterator::filter` expects 2 arguments".into());
            }
            check_fn_mut(&func, symbol)?;
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .ok_or("could not resolve item type for `Iterator::filter`")?;
            (LazyKind::Filter { func }, item_ty)
        }
        "Iterator::filter_map" => {
            let func = args
                .next()
                .ok_or("native method `Iterator::filter_map` expects 2 arguments")?;
            if args.next().is_some() {
                return Err("native method `Iterator::filter_map` expects 2 arguments".into());
            }
            check_fn_mut(&func, symbol)?;
            let item_ty = expected_iter_item(expected)
                .or_else(|| match Type::of_value(&func) {
                    Some(Type::Function { return_type, .. }) => match *return_type {
                        Type::Option(inner) if inner.is_concrete_type() => Some(*inner),
                        _ => None,
                    },
                    _ => None,
                })
                .ok_or("could not resolve output item type for `Iterator::filter_map`")?;
            (LazyKind::FilterMap { func }, item_ty)
        }
        _ => return Err(format!("unknown lazy adapter `{symbol}`")),
    };

    let option_ty = Type::Option(Box::new(item_ty.clone()));
    let output = PreparedOption::new(&context.storage(), &option_ty, None)?;
    let cursor = NativeCursor::from_lazy(LazyAdapter::new(lazy_source, kind), output);
    Value::from_cursor(rils_stdlib::stdlib::iterator::iter_type(item_ty), cursor)
}

fn classify_source(
    source_val: Value,
    source_ty: Option<&Type>,
    script_next_fn: Option<Value>,
) -> Result<(Option<Type>, LazySource), String> {
    if let Value::Native(object) = &source_val
        && let Ok(item_ty) = object.with::<NativeCursor, _>(|cursor| cursor.item_type().clone())
    {
        return Ok((Some(item_ty), LazySource::CursorObject(object.clone())));
    }
    if is_builtin_non_cursor_iterator(&source_val) {
        let item_ty =
            source_ty.and_then(rils_frontend::standard_library::builtin_iterator_item_type);
        return Ok((item_ty, LazySource::Builtin(source_val)));
    }
    let item_ty = source_ty
        .and_then(rils_frontend::standard_library::builtin_iterator_item_type)
        .or_else(|| {
            script_next_fn
                .as_ref()
                .and_then(|func| match Type::of_value(func) {
                    Some(Type::Function { return_type, .. }) => match *return_type {
                        Type::Option(inner) if inner.is_concrete_type() => Some(*inner),
                        _ => None,
                    },
                    _ => None,
                })
        });
    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    storage.borrow_mut().initialize(source_val);
    Ok((
        item_ty,
        LazySource::Script {
            storage,
            next_fn: script_next_fn,
        },
    ))
}

fn is_builtin_non_cursor_iterator(value: &Value) -> bool {
    crate::value::native_ops::declared_method(value, crate::value::native_ops::NEXT).is_some()
}

fn expected_iter_item(expected: Option<&Type>) -> Option<Type> {
    let Type::Named { name, arguments } = expected? else {
        return None;
    };
    if matches!(name.as_str(), "Iter" | "core::iter::Iter")
        && arguments.len() == 1
        && arguments[0].is_concrete_type()
    {
        Some(arguments[0].clone())
    } else {
        None
    }
}

fn check_fn_mut(func: &Value, symbol: &str) -> Result<(), String> {
    let Some(callable) = func.callable() else {
        return Err(format!("`{symbol}` requires a callable argument"));
    };
    if !callable.capability().satisfies(CallableKind::Mut) {
        return Err(format!(
            "`{symbol}` requires a repeatable FnMut callable, found FnOnce"
        ));
    }
    Ok(())
}
