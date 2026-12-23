//! Native lazy adapter constructors and callback-aware cursor advancement.
use std::{cell::RefCell, rc::Rc};

use crate::value::callable::CallableKind;

mod consumers;
pub use consumers::{eval_iterator_consumer, is_iterator_consumer_symbol};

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
            | "Iterator::zip"
            | "Iterator::chain"
            | "Iterator::flat_map"
            | "Iterator::flatten"
            | "Iterator::take_while"
            | "Iterator::skip_while"
            | "Iterator::copied"
            | "Iterator::cloned"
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

struct NoopCallbacks;

impl NativeCallbacks<String> for NoopCallbacks {
    fn invoke(&mut self, _callable: &Value, _arguments: Vec<Value>) -> Result<Value, String> {
        Err("callback execution is unavailable in this native call".into())
    }

    fn invoke_trait(
        &mut self,
        _receiver: &Value,
        _trait_type: &Type,
        _method: &str,
        _arguments: Vec<Value>,
    ) -> Result<Option<Value>, String> {
        Ok(None)
    }
}

/// Evaluates an iterator consumer (`min`/`max`) without re-entrant script callbacks.
pub fn eval_iterator_consumer_noop(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
) -> Result<Value, String> {
    let mut noop = NoopCallbacks;
    eval_iterator_consumer(symbol, arguments, context, None, None, &mut noop).map_err(|error| {
        match error {
            NativeCallError::Bridge(msg) | NativeCallError::Callback(msg) => msg,
        }
    })
}

/// Constructs a lazy `Iter<T>` without re-entrant script callbacks.
pub fn construct_lazy_adapter(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    script_next_fn: Option<Value>,
) -> Result<Value, String> {
    let mut noop = NoopCallbacks;
    construct_lazy_adapter_with_callbacks(
        symbol,
        arguments,
        context,
        expected,
        script_next_fn,
        &mut noop,
    )
    .map_err(|error| match error {
        NativeCallError::Bridge(msg) | NativeCallError::Callback(msg) => msg,
    })
}

/// Constructs a lazy `Iter<T>` for all lazy `Iterator` adapters, supporting `IntoIterator`
/// conversion callbacks for `zip` and `chain`.
pub fn construct_lazy_adapter_with_callbacks<E>(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    script_next_fn: Option<Value>,
    callbacks: &mut impl NativeCallbacks<E>,
) -> Result<Value, NativeCallError<E>> {
    let mut args = arguments.into_iter();
    let source_val = args.next().ok_or_else(|| {
        NativeCallError::Bridge(format!("native method `{symbol}` requires a receiver"))
    })?;
    let source_ty = Type::of_value(&source_val);

    let (source_item_ty, lazy_source) =
        classify_source(source_val, source_ty.as_ref(), script_next_fn)
            .map_err(NativeCallError::Bridge)?;

    let (kind, item_ty) = match symbol {
        "Iterator::take" | "Iterator::skip" => {
            let count_val = args.next().ok_or_else(|| {
                NativeCallError::Bridge(format!("native method `{symbol}` expects 2 arguments"))
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(format!(
                    "native method `{symbol}` expects 2 arguments"
                )));
            }
            let count = count_val
                .get_cloned::<usize>()
                .map_err(|_| NativeCallError::Bridge(format!("`{symbol}` count must be usize")))?;
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .ok_or_else(|| {
                    NativeCallError::Bridge(format!("could not resolve item type for `{symbol}`"))
                })?;
            let kind = if symbol == "Iterator::take" {
                LazyKind::Take { remaining: count }
            } else {
                LazyKind::Skip { remaining: count }
            };
            (kind, item_ty)
        }
        "Iterator::enumerate" => {
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::enumerate` expects 1 argument".into(),
                ));
            }
            let item_ty = expected_iter_item(expected)
                .or_else(|| {
                    source_item_ty
                        .map(|item| Type::Tuple(vec![Type::Integer(IntegerType::Usize), item]))
                })
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve item type for `Iterator::enumerate`".into(),
                    )
                })?;
            (LazyKind::Enumerate { index: 0 }, item_ty)
        }
        "Iterator::map" => {
            let func = args.next().ok_or_else(|| {
                NativeCallError::Bridge("native method `Iterator::map` expects 2 arguments".into())
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::map` expects 2 arguments".into(),
                ));
            }
            check_fn_mut(&func, symbol).map_err(NativeCallError::Bridge)?;
            let item_ty = expected_iter_item(expected)
                .or_else(|| match Type::of_value(&func) {
                    Some(Type::Function { return_type, .. }) if return_type.is_concrete_type() => {
                        Some(*return_type)
                    }
                    _ => None,
                })
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve output item type for `Iterator::map`".into(),
                    )
                })?;
            (LazyKind::Map { func }, item_ty)
        }
        "Iterator::filter" => {
            let func = args.next().ok_or_else(|| {
                NativeCallError::Bridge(
                    "native method `Iterator::filter` expects 2 arguments".into(),
                )
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::filter` expects 2 arguments".into(),
                ));
            }
            check_fn_mut(&func, symbol).map_err(NativeCallError::Bridge)?;
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve item type for `Iterator::filter`".into(),
                    )
                })?;
            (LazyKind::Filter { func }, item_ty)
        }
        "Iterator::filter_map" => {
            let func = args.next().ok_or_else(|| {
                NativeCallError::Bridge(
                    "native method `Iterator::filter_map` expects 2 arguments".into(),
                )
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::filter_map` expects 2 arguments".into(),
                ));
            }
            check_fn_mut(&func, symbol).map_err(NativeCallError::Bridge)?;
            let item_ty = expected_iter_item(expected)
                .or_else(|| match Type::of_value(&func) {
                    Some(Type::Function { return_type, .. }) => match *return_type {
                        Type::Option(inner) if inner.is_concrete_type() => Some(*inner),
                        _ => None,
                    },
                    _ => None,
                })
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve output item type for `Iterator::filter_map`".into(),
                    )
                })?;
            (LazyKind::FilterMap { func }, item_ty)
        }
        "Iterator::zip" => {
            let other_val = args.next().ok_or_else(|| {
                NativeCallError::Bridge("native method `Iterator::zip` expects 2 arguments".into())
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::zip` expects 2 arguments".into(),
                ));
            }
            let other_ty = Type::of_value(&other_val);
            let second_source = LazySource::into_from_iterable(other_val, context, callbacks)?;
            let second_item_ty = lazy_source_item_type(&second_source)
                .or_else(|| other_ty.as_ref().and_then(iterable_item_type));
            let item_ty = expected_iter_item(expected)
                .or_else(|| Some(Type::Tuple(vec![source_item_ty?, second_item_ty?])))
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve item type for `Iterator::zip`".into(),
                    )
                })?;
            (
                LazyKind::Zip {
                    second: Box::new(second_source),
                },
                item_ty,
            )
        }
        "Iterator::chain" => {
            let other_val = args.next().ok_or_else(|| {
                NativeCallError::Bridge(
                    "native method `Iterator::chain` expects 2 arguments".into(),
                )
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::chain` expects 2 arguments".into(),
                ));
            }
            let other_ty = Type::of_value(&other_val);
            let second_source = LazySource::into_from_iterable(other_val, context, callbacks)?;
            let second_item_ty = lazy_source_item_type(&second_source)
                .or_else(|| other_ty.as_ref().and_then(iterable_item_type));
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .or(second_item_ty)
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve item type for `Iterator::chain`".into(),
                    )
                })?;
            (
                LazyKind::Chain {
                    first_done: false,
                    second: Box::new(second_source),
                },
                item_ty,
            )
        }
        "Iterator::flat_map" => {
            let func = args.next().ok_or_else(|| {
                NativeCallError::Bridge(
                    "native method `Iterator::flat_map` expects 2 arguments".into(),
                )
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::flat_map` expects 2 arguments".into(),
                ));
            }
            check_fn_mut(&func, symbol).map_err(NativeCallError::Bridge)?;
            let item_ty = expected_iter_item(expected)
                .or_else(|| match Type::of_value(&func) {
                    Some(Type::Function { return_type, .. }) => iterable_item_type(&return_type),
                    _ => None,
                })
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve output item type for `Iterator::flat_map`".into(),
                    )
                })?;
            (
                LazyKind::FlatMap {
                    func,
                    current_inner: None,
                },
                item_ty,
            )
        }
        "Iterator::flatten" => {
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(
                    "native method `Iterator::flatten` expects 1 argument".into(),
                ));
            }
            let item_ty = expected_iter_item(expected)
                .or_else(|| source_item_ty.as_ref().and_then(iterable_item_type))
                .ok_or_else(|| {
                    NativeCallError::Bridge(
                        "could not resolve output item type for `Iterator::flatten`".into(),
                    )
                })?;
            (
                LazyKind::Flatten {
                    current_inner: None,
                },
                item_ty,
            )
        }
        "Iterator::take_while" | "Iterator::skip_while" => {
            let func = args.next().ok_or_else(|| {
                NativeCallError::Bridge(format!("native method `{symbol}` expects 2 arguments"))
            })?;
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(format!(
                    "native method `{symbol}` expects 2 arguments"
                )));
            }
            check_fn_mut(&func, symbol).map_err(NativeCallError::Bridge)?;
            let item_ty = expected_iter_item(expected)
                .or(source_item_ty)
                .ok_or_else(|| {
                    NativeCallError::Bridge(format!("could not resolve item type for `{symbol}`"))
                })?;
            let kind = if symbol == "Iterator::take_while" {
                LazyKind::TakeWhile { func, done: false }
            } else {
                LazyKind::SkipWhile {
                    func,
                    skipping: true,
                }
            };
            (kind, item_ty)
        }
        "Iterator::copied" | "Iterator::cloned" => {
            if args.next().is_some() {
                return Err(NativeCallError::Bridge(format!(
                    "native method `{symbol}` expects 1 argument"
                )));
            }
            let item_ty = expected_iter_item(expected)
                .or(match source_item_ty {
                    Some(Type::Reference {
                        mutable: false,
                        inner,
                    }) => Some(*inner),
                    _ => None,
                })
                .ok_or_else(|| {
                    NativeCallError::Bridge(format!("could not resolve item type for `{symbol}`"))
                })?;
            let kind = if symbol == "Iterator::copied" {
                LazyKind::Copied
            } else {
                LazyKind::Cloned
            };
            (kind, item_ty)
        }
        _ => {
            return Err(NativeCallError::Bridge(format!(
                "unknown lazy adapter `{symbol}`"
            )));
        }
    };

    let option_ty = Type::Option(Box::new(item_ty.clone()));
    let output = PreparedOption::new(&context.storage(), &option_ty, None)
        .map_err(NativeCallError::Bridge)?;
    let cursor = NativeCursor::from_lazy(LazyAdapter::new(lazy_source, kind), output);
    Value::from_cursor(rils_stdlib::stdlib::iterator::iter_type(item_ty), cursor)
        .map_err(NativeCallError::Bridge)
}

fn lazy_source_item_type(source: &LazySource) -> Option<Type> {
    match source {
        LazySource::CursorObject(object) => object
            .with::<NativeCursor, _>(|cursor| cursor.item_type().clone())
            .ok(),
        LazySource::Builtin(value) => Type::of_value(value)
            .as_ref()
            .and_then(rils_frontend::standard_library::builtin_iterator_item_type),
        LazySource::Script { storage, next_fn } => {
            let value_ty = storage
                .borrow()
                .read()
                .ok()
                .and_then(|v| Type::of_value(&v));
            value_ty
                .as_ref()
                .and_then(rils_frontend::standard_library::builtin_iterator_item_type)
                .or_else(|| {
                    next_fn
                        .as_ref()
                        .and_then(|func| match Type::of_value(func) {
                            Some(Type::Function { return_type, .. }) => match *return_type {
                                Type::Option(inner) if inner.is_concrete_type() => Some(*inner),
                                _ => None,
                            },
                            _ => None,
                        })
                })
        }
    }
}

fn iterable_item_type(ty: &Type) -> Option<Type> {
    if let Type::Reference { mutable, inner } = ty
        && let Type::Slice(element) = inner.as_ref()
    {
        return Some(Type::Reference {
            mutable: *mutable,
            inner: element.clone(),
        });
    }
    rils_frontend::standard_library::builtin_into_iterator_item_type(ty)
        .or_else(|| rils_frontend::standard_library::builtin_iterator_item_type(ty))
}

pub(super) fn classify_source(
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
