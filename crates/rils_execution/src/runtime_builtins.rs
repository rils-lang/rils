#[cfg(test)]
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use crate::{types::Type, value::Value};

#[cfg(test)]
use crate::value::NativeCursor;

mod callback;
mod context;
pub(crate) mod context_call;
pub(crate) mod cursor;
mod enum_call;
pub use context_call::{
    NativeServices, TraitCallback, call as call_native_context_symbol,
    call_owned_with_callbacks as call_native_context_owned_symbol_with_callbacks,
    call_owned_with_declarations as call_native_context_owned_symbol,
    call_with_declarations as call_native_context_symbol_with_declarations,
    call_with_services as call_native_context_symbol_with_services, clone_with_callbacks,
    compare_script, lookup_map_slot, publish_native, read_native, receiver_reference, same_trait,
    test_comparison, test_partial_equal,
};
mod opaque;
pub use context::NativeOwnedContext;
pub(crate) use context::resolve_layout;
mod indexed_iter;
pub mod lazy_adapters;
mod linked;
mod member_site;
pub use linked::{LinkedNative, NativeCallbacks};
pub(crate) use member_site::MemberSite;
mod native;
mod native_trait;
pub use native_trait::native_owned_trait_symbol;
pub(crate) mod input;
mod instance;
pub(crate) mod output;
mod sequence_access;

pub type NativeCallback<'a, E> = dyn FnMut(&Value, Vec<Value>) -> Result<Value, E> + 'a;

#[derive(Debug)]
pub enum NativeCallError<E> {
    Bridge(String),
    Callback(E),
}

impl<E> From<String> for NativeCallError<E> {
    fn from(message: String) -> Self {
        Self::Bridge(message)
    }
}

impl<E> From<&str> for NativeCallError<E> {
    fn from(message: &str) -> Self {
        Self::Bridge(message.to_owned())
    }
}

/// Calls a native standard-library method by the path generated from its declaration.
/// Returns `None` when no native bridge has been generated for the symbol yet.
pub fn call_native_symbol(symbol: &str, arguments: &[Value]) -> Option<Result<Value, String>> {
    if native::is_context_owned_symbol(symbol) {
        let borrowed = rils_builtins::native_member_owner(symbol).is_some_and(|(_, member)| {
            matches!(
                member.receiver,
                Some(rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable)
            ) && member.signature.is_some_and(|signature| {
                signature.parameters.iter().all(|parameter| {
                    matches!(
                        parameter,
                        rils_builtins::TypePattern::Reference { .. }
                            | rils_builtins::TypePattern::KeyRef(_)
                    )
                })
            })
        });
        return Some(if borrowed {
            call_native_owned_symbol(symbol, arguments.to_vec(), &NativeOwnedContext::default())
                .expect("context symbol is registered")
        } else {
            Err("owned native call requires an owned argument frame".into())
        });
    }
    if native::is_context_symbol(symbol) {
        return call_native_context_symbol(symbol, arguments, &mut |_, trait_type, method, _| {
            let declared_receiver_callback =
                rils_builtins::native_definitions::RECEIVER_CALLBACK_REQUIREMENTS
                    .iter()
                    .any(|(native, trait_name, callback_method, _)| {
                        *native == symbol
                            && *callback_method == method
                            && same_trait(trait_name, &trait_type.to_string())
                    });
            if declared_receiver_callback
                || rils_builtins::native_function(symbol).is_some_and(|item| item.entry.is_some())
                || rils_builtins::call_entry(symbol).is_some()
            {
                Ok(None)
            } else {
                Err::<Option<Value>, String>("native trait callback context is unavailable".into())
            }
        })
        .map(|result| {
            result.map_err(|error| match error {
                NativeCallError::Bridge(message) | NativeCallError::Callback(message) => message,
            })
        });
    }
    if is_native_constructor_symbol(symbol) {
        return Some(Err(
            "native construction requires an owned call with a type context".into(),
        ));
    }
    native::call_symbol(symbol, arguments).or_else(|| {
        if let Some((declaration, target)) = rils_builtins::intrinsic_by_symbol(symbol) {
            return Some(crate::numeric::execute_intrinsic(
                declaration.symbol,
                target,
                arguments,
            ));
        }
        if let Some((declaration, _)) = rils_builtins::native_member_owner(symbol)
            && declaration.kind == rils_builtins::BuiltinKind::Trait
        {
            return Some(Err(format!(
                "trait method `{symbol}` has no native adapter for this receiver"
            )));
        }
        None
    })
}

/// Dispatches a native method that consumes its arguments without cloning them.
pub fn call_native_owned_symbol(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
) -> Option<Result<Value, String>> {
    if is_native_constructor_symbol(symbol) {
        return call_native_constructor_symbol(symbol, arguments, context, None);
    }
    if lazy_adapters::is_lazy_adapter_symbol(symbol) {
        return Some(lazy_adapters::construct_lazy_adapter(
            symbol, arguments, context, None, None,
        ));
    }
    if lazy_adapters::is_iterator_consumer_symbol(symbol) {
        return Some(lazy_adapters::eval_iterator_consumer_noop(
            symbol, arguments, context,
        ));
    }
    if native::is_context_owned_symbol(symbol) {
        return call_native_context_owned_symbol(symbol, arguments, context, &mut |_, _, _, _| {
            Ok::<Option<Value>, String>(None)
        })
        .map(|result| {
            result.map_err(|error| match error {
                NativeCallError::Bridge(message) | NativeCallError::Callback(message) => message,
            })
        });
    }
    native::call_owned_symbol(symbol, arguments, context)
}

pub fn requires_owned_native_call(symbol: &str) -> bool {
    is_native_constructor_symbol(symbol)
        || lazy_adapters::is_lazy_adapter_symbol(symbol)
        || lazy_adapters::is_iterator_consumer_symbol(symbol)
        || native::is_context_owned_symbol(symbol)
        || native::is_owned_symbol(symbol)
        || requires_native_callback(symbol)
        || owned_sum_member(symbol).is_some()
}

pub fn is_native_context_owned_symbol(symbol: &str) -> bool {
    native::is_context_owned_symbol(symbol)
}

fn is_native_constructor_symbol(symbol: &str) -> bool {
    native::is_constructor_symbol(symbol)
}

/// Calls a declared storage constructor with the complete result type, when available.
pub fn call_native_constructor_symbol(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
) -> Option<Result<Value, String>> {
    native::call_constructor_symbol(symbol, arguments, context, expected)
}

pub fn requires_native_callback(symbol: &str) -> bool {
    rils_builtins::requires_native_callback(symbol)
}

fn owned_sum_member(
    symbol: &str,
) -> Option<(
    &'static rils_builtins::BuiltinDeclaration,
    &'static rils_builtins::BuiltinMember,
)> {
    let (owner, member) = rils_builtins::native_member_owner(symbol)?;
    (owner.kind == rils_builtins::BuiltinKind::Enum
        && matches!(
            member.receiver,
            Some(rils_builtins::ReceiverMode::Owned | rils_builtins::ReceiverMode::Mutable)
        )
        && member.native_bridge)
        .then_some((owner, member))
}

/// Calls an exported symbol with owned arguments and a fallible callable hook.
/// `expected` supplies the complete result witness for generic outputs,
/// including constructors and branches on which the callback is not invoked.
pub fn call_native_symbol_with_callback<E>(
    symbol: &str,
    arguments: Vec<Value>,
    context: &NativeOwnedContext,
    expected: Option<&Type>,
    callback: &mut NativeCallback<'_, E>,
) -> Option<Result<Value, NativeCallError<E>>> {
    if is_native_constructor_symbol(symbol) {
        call_native_constructor_symbol(symbol, arguments, context, expected)
            .map(|result| result.map_err(Into::into))
    } else if lazy_adapters::is_lazy_adapter_symbol(symbol) {
        Some(
            lazy_adapters::construct_lazy_adapter(symbol, arguments, context, expected, None)
                .map_err(Into::into),
        )
    } else if requires_native_callback(symbol) {
        let contract = rils_builtins::native_signature(symbol)?;
        if let Err(message) = callback::check_arguments(symbol, contract, &arguments) {
            return Some(Err(NativeCallError::Bridge(message)));
        }
        native::call_callback_symbol(symbol, arguments, context, expected, callback)
            .map(|result| callback::check_result(result?, expected).map_err(Into::into))
    } else if requires_owned_native_call(symbol) {
        call_native_owned_symbol(symbol, arguments, context)
            .map(|result| result.map_err(Into::into))
    } else {
        call_native_symbol(symbol, &arguments).map(|result| result.map_err(Into::into))
    }
}

#[cfg(test)]
fn owned_iterator_value(items: VecDeque<Value>, element_type: Type) -> Value {
    let mut codec = crate::value::record_codec::NativeRecordCodec::default();
    let layout = codec.resolve_layout(&element_type, &[]).unwrap();
    let items = items
        .into_iter()
        .map(|value| codec.into_native(value, layout.clone()).unwrap())
        .collect();
    Value::from_cursor(
        rils_stdlib::stdlib::iterator::iter_type(element_type),
        NativeCursor::from_native(items, layout, codec).unwrap(),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{environment::StorageSlot, value::ReferenceValue};

    fn mutable_receiver(value: Value) -> Value {
        let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        storage.borrow_mut().initialize(value);
        Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, true)))
    }

    #[test]
    fn option_and_result_state_members_use_native_symbols() {
        let option = NativeOwnedContext::default()
            .storage()
            .construct_option(
                &Type::Option(Box::new(Type::I32)),
                Some(Value::from(crate::value::native_i32(7))),
            )
            .unwrap();
        let result = NativeOwnedContext::default()
            .storage()
            .construct_result(
                &Type::Result(Box::new(Type::I32), Box::new(Type::String)),
                Err(Value::from(crate::value::native_string("failed"))),
            )
            .unwrap();
        let cases = [
            (
                "core::option::option::is_some",
                option.clone(),
                Value::from(crate::value::native_bool(true)),
            ),
            (
                "core::option::option::is_none",
                option,
                Value::from(crate::value::native_bool(false)),
            ),
            (
                "core::result::result::is_ok",
                result.clone(),
                Value::from(crate::value::native_bool(false)),
            ),
            (
                "core::result::result::is_err",
                result,
                Value::from(crate::value::native_bool(true)),
            ),
        ];

        for (symbol, receiver, expected) in cases {
            assert_eq!(call_native_symbol(symbol, &[receiver]), Some(Ok(expected)));
        }
    }

    #[test]
    fn unwrap_members_preserve_success_and_failure_paths() {
        let symbol = rils_builtins::builtin_member("Option", "unwrap")
            .unwrap()
            .native_symbol
            .unwrap();
        let context = NativeOwnedContext {
            structs: Vec::new(),
            enums: Vec::new(),
            ..Default::default()
        };
        let option = NativeOwnedContext::default()
            .storage()
            .construct_option(
                &Type::Option(Box::new(Type::I32)),
                Some(Value::from(crate::value::native_i32(7))),
            )
            .unwrap();
        assert_eq!(
            call_native_owned_symbol(symbol, vec![option], &context)
                .unwrap()
                .unwrap(),
            Value::from(crate::value::native_i32(7))
        );

        let missing = context.none(&Type::I32).unwrap();
        assert!(
            call_native_owned_symbol(symbol, vec![missing], &context)
                .unwrap()
                .unwrap_err()
                .contains("None")
        );
    }

    #[test]
    fn mutable_members_update_their_receivers() {
        let vector = mutable_receiver(
            NativeOwnedContext::default()
                .empty_collection(&Type::Named {
                    name: "Vec".into(),
                    arguments: vec![Type::I32],
                })
                .unwrap(),
        );
        assert_eq!(
            call_native_owned_symbol(
                rils_builtins::builtin_member("Vec", "push")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                vec![vector.clone(), Value::from(crate::value::native_i32(7))],
                &NativeOwnedContext::default()
            )
            .unwrap()
            .unwrap(),
            Value::from(crate::value::native_unit())
        );
        let Some(vector) = &vector.as_reference() else {
            unreachable!();
        };

        vector
            .with_native_view(|view| {
                assert_eq!(view.sequence_len().unwrap(), 1);
                assert_eq!(
                    view.sequence_item(0)
                        .unwrap()
                        .with_rust::<i32, _>(|value| *value)
                        .unwrap(),
                    7
                );
            })
            .unwrap();
        let context = NativeOwnedContext::default();
        let option = mutable_receiver(
            context
                .storage()
                .construct_option(
                    &Type::Option(Box::new(Type::I32)),
                    Some(Value::from(crate::value::native_i32(3))),
                )
                .unwrap(),
        );
        assert_eq!(
            call_native_owned_symbol(
                rils_builtins::builtin_member("Option", "take")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                vec![option.clone()],
                &context,
            )
            .unwrap()
            .unwrap(),
            NativeOwnedContext::default()
                .storage()
                .construct_option(
                    &Type::Option(Box::new(Type::I32)),
                    Some(Value::from(crate::value::native_i32(3)))
                )
                .unwrap()
        );
        let Some(option) = &option.as_reference() else {
            unreachable!();
        };
        let value = option.read().unwrap();
        assert!(
            !value
                .with_native_view(|view| view.option_is_some())
                .unwrap()
                .unwrap()
        );
        assert_eq!(
            Type::of_value(&value),
            Some(Type::Option(Box::new(Type::I32)))
        );

        let iterator = mutable_receiver(owned_iterator_value(
            VecDeque::from([Value::from(crate::value::native_i32(11))]),
            Type::I32,
        ));
        let next_symbol = rils_builtins::builtin_member("Iterator", "next")
            .unwrap()
            .native_symbol
            .unwrap();
        assert_eq!(
            call_native_symbol(next_symbol, std::slice::from_ref(&iterator))
                .unwrap()
                .unwrap(),
            NativeOwnedContext::default()
                .storage()
                .construct_option(
                    &Type::Option(Box::new(Type::I32)),
                    Some(Value::from(crate::value::native_i32(11)))
                )
                .unwrap()
        );
        assert!(
            call_native_symbol(next_symbol, &[iterator])
                .unwrap()
                .unwrap()
                .with_native_view(|view| view.option_is_some())
                .unwrap()
                .is_ok_and(|present| !present)
        );

        let range = mutable_receiver(
            NativeOwnedContext::default()
                .syntax_constructor(
                    "range",
                    vec![
                        Value::from(crate::value::native_i32(2)),
                        Value::from(crate::value::native_i32(3)),
                    ],
                )
                .unwrap(),
        );
        assert_eq!(
            call_native_symbol(
                rils_builtins::builtin_member("Range", "next")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                std::slice::from_ref(&range),
            )
            .unwrap()
            .unwrap(),
            NativeOwnedContext::default()
                .storage()
                .construct_option(
                    &Type::Option(Box::new(Type::I32)),
                    Some(Value::from(crate::value::native_i32(2)))
                )
                .unwrap()
        );
    }

    #[test]
    fn mutable_members_reject_non_reference_receivers() {
        assert!(
            call_native_owned_symbol(
                rils_builtins::builtin_member("Vec", "push")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                vec![
                    Value::from(crate::value::native_unit()),
                    Value::from(crate::value::native_i32(1))
                ],
                &NativeOwnedContext::default()
            )
            .unwrap()
            .unwrap_err()
            .contains("mutable reference")
        );
        assert!(
            call_native_owned_symbol(
                rils_builtins::builtin_member("Option", "take")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                vec![Value::from(crate::value::native_unit())],
                &NativeOwnedContext::default(),
            )
            .unwrap()
            .unwrap_err()
            .contains("mutable binding")
        );
        assert!(
            call_native_symbol(
                rils_builtins::builtin_member("Iterator", "next")
                    .unwrap()
                    .native_symbol
                    .unwrap(),
                &[owned_iterator_value(VecDeque::new(), Type::I32)],
            )
            .unwrap()
            .unwrap_err()
            .contains("borrowed receiver")
        );
    }
}
