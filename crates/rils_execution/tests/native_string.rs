use rils_builtins::{TypePattern, builtin};
use rils_execution::{Value, runtime_builtins};

fn string(value: &str) -> Value {
    Value::from(rils_execution::value::native_string(value))
}

#[test]
fn generated_string_bridge_borrows_native_and_projected_receivers() {
    use rils_execution::{
        Type,
        environment::StorageSlot,
        value::{
            ReferenceValue, native_instance::NativeInstancePlace, storage::TypedStorageContext,
        },
    };
    use std::{cell::RefCell, rc::Rc};
    let context = TypedStorageContext::new(&[], &[]);
    let Value::Dynamic(tuple) = context
        .construct_tuple(
            &Type::Tuple(vec![Type::String, Type::String]),
            vec![string("éclair"), string("moved")],
        )
        .unwrap()
    else {
        panic!("native tuple")
    };
    let place = NativeInstancePlace::new(tuple.clone()).unwrap();
    drop(place.field("1").unwrap().take().unwrap());
    let projected = Value::from_reference(Rc::new(
        place.field("0").unwrap().borrow(false, None).unwrap(),
    ));
    let native_leaf = context
        .construct_option(
            &Type::Option(Box::new(Type::String)),
            Some(string("éclair")),
        )
        .unwrap();
    let native_leaf = rils_execution::value::dynamic_option::take_owned(native_leaf)
        .unwrap()
        .unwrap();
    for receiver in [string("éclair"), native_leaf, projected] {
        assert_eq!(
            call("core::str::str::len", vec![receiver.clone()])
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            7
        );
        assert!(
            call(
                "core::str::str::contains",
                vec![receiver.clone(), Value::from_static_str("é")]
            )
            .unwrap()
            .get_cloned::<bool>()
            .unwrap()
        );
        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        slot.borrow_mut().initialize(receiver);
        let reference =
            Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), false)));
        assert_eq!(
            call("core::str::str::len", vec![reference.clone()])
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            7
        );
        assert_eq!(reference.get_cloned::<String>().unwrap(), "éclair");
        let _writing = slot.borrow_mut();
        let error = call("core::str::str::len", vec![reference.clone()]).unwrap_err();
        assert!(error.contains("mutably accessed"), "{error}");
    }
    assert!(Value::Dynamic(tuple).is_partially_moved());
}

#[test]
fn string_uses_native_storage_across_clone_and_display() {
    let value = string("héllo");
    let Value::Native(object) = &value else {
        panic!("string must use native storage");
    };
    assert!(!object.is_inline());
    assert!(!value.is_copy());
    assert_eq!(object.descriptor().rils_type().to_string(), "string");
    assert_eq!(value.get_cloned::<String>().ok().as_deref(), Some("héllo"));
    assert_eq!(value.to_string(), "héllo");
    assert_eq!(format!("{value:?}"), "\"héllo\"");
    assert_eq!(value.clone_owned().unwrap(), value);
}

fn call(symbol: &str, arguments: Vec<Value>) -> Result<Value, String> {
    if runtime_builtins::requires_owned_native_call(symbol) {
        runtime_builtins::call_native_owned_symbol(symbol, arguments, &Default::default())
            .expect("owned string method")
    } else {
        runtime_builtins::call_native_symbol(symbol, &arguments).expect("exported string method")
    }
}

#[test]
fn shared_receiver_str_methods_borrow_str_pattern_arguments() {
    let member = rils_builtins::builtin_member("str", "contains").unwrap();
    assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Shared));
    assert_eq!(member.signature.unwrap().parameters.len(), 1);
    let receiver = Value::from_static_str("abcdef");
    let pattern = Value::from_static_str("bcd");
    assert!(
        call("core::str::str::contains", vec![receiver.clone(), pattern])
            .unwrap()
            .get_cloned::<bool>()
            .unwrap()
    );
    assert_eq!(receiver.get_cloned::<String>().unwrap(), "abcdef");
}

#[test]
fn all_string_and_str_members_have_native_bindings() {
    use rils_execution::{environment::StorageSlot, value::ReferenceValue};
    use std::{cell::RefCell, rc::Rc};
    let env = rils_execution::environment::Environment::global();
    rils_execution::standard_library::install(&env);
    let declarations = runtime_builtins::NativeOwnedContext::from_environment(&env.borrow());
    for owner in ["string", "str"] {
        let declaration = builtin(owner).unwrap();
        for method in declaration.members {
            let symbol = method.native_symbol.unwrap();
            let signature = method.signature.unwrap();
            let mut arguments = Vec::new();
            if let Some(receiver_mode) = method.receiver {
                if owner == "str" {
                    arguments.push(Value::from_static_str(" abc abc "));
                } else {
                    match receiver_mode {
                        rils_builtins::ReceiverMode::Owned => {
                            arguments.push(string(" abc abc "));
                        }
                        rils_builtins::ReceiverMode::Shared => {
                            let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
                            slot.borrow_mut().initialize(string(" abc abc "));
                            arguments.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(slot, false),
                            )));
                        }
                        rils_builtins::ReceiverMode::Mutable => {
                            let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
                            slot.borrow_mut().initialize(string(" abc abc "));
                            arguments.push(Value::from_reference(Rc::new(
                                ReferenceValue::new_storage(slot, true),
                            )));
                        }
                    }
                }
            }
            for parameter in signature.parameters {
                arguments.push(match parameter {
                    TypePattern::Usize => Value::from(rils_execution::value::native_usize(2)),
                    TypePattern::Char => Value::from(rils_execution::value::native_char('!')),
                    TypePattern::Named { path: "Range", .. } => {
                        let range_ty = rils_execution::Type::Named {
                            name: "Range".into(),
                            arguments: vec![rils_execution::Type::USIZE],
                        };
                        let ctx = runtime_builtins::NativeOwnedContext::default();
                        ctx.syntax_constructor(
                            "range",
                            vec![
                                Value::from(rils_execution::value::native_usize(0)),
                                Value::from(rils_execution::value::native_usize(2)),
                            ],
                        )
                        .unwrap_or_else(|error| panic!("range for {range_ty}: {error}"))
                    }
                    TypePattern::Named {
                        path: "Vec",
                        arguments: [TypePattern::U8],
                    } => {
                        let vec_ty = rils_execution::Type::Named {
                            name: "Vec".into(),
                            arguments: vec![rils_execution::Type::Integer(
                                rils_execution::IntegerType::U8,
                            )],
                        };
                        let ctx = runtime_builtins::NativeOwnedContext::default();
                        let vec_new = builtin("Vec")
                            .unwrap()
                            .member("new")
                            .unwrap()
                            .native_symbol
                            .unwrap();
                        let vec_push = builtin("Vec")
                            .unwrap()
                            .member("push")
                            .unwrap()
                            .native_symbol
                            .unwrap();
                        let vec_val = runtime_builtins::call_native_symbol_with_callback(
                            vec_new,
                            Vec::new(),
                            &ctx,
                            Some(&vec_ty),
                            &mut |_, _| -> Result<Value, String> { unreachable!() },
                        )
                        .expect("Vec::new")
                        .unwrap();
                        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
                        slot.borrow_mut().initialize(vec_val);
                        let vec_ref = Value::from_reference(Rc::new(ReferenceValue::new_storage(
                            slot.clone(),
                            true,
                        )));
                        for byte in b"hi" {
                            runtime_builtins::call_native_owned_symbol(
                                vec_push,
                                vec![
                                    vec_ref.clone(),
                                    Value::from(rils_execution::value::native_u8(*byte)),
                                ],
                                &ctx,
                            )
                            .expect("Vec::push")
                            .unwrap();
                        }
                        drop(vec_ref);
                        slot.borrow_mut().take().unwrap()
                    }
                    TypePattern::Reference {
                        mutable: false,
                        inner: TypePattern::Slice(TypePattern::U8),
                    } => {
                        let array_ty = rils_execution::Type::Array {
                            element: Box::new(rils_execution::Type::Integer(
                                rils_execution::IntegerType::U8,
                            )),
                            length: 2,
                        };
                        let storage =
                            rils_execution::value::storage::TypedStorageContext::new(&[], &[]);
                        let array = storage
                            .construct_array(
                                &array_ty,
                                vec![
                                    Value::from(rils_execution::value::native_u8(b'h')),
                                    Value::from(rils_execution::value::native_u8(b'i')),
                                ],
                            )
                            .unwrap();
                        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
                        slot.borrow_mut().initialize(array);
                        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, false)))
                    }
                    _ => Value::from_static_str("abc"),
                });
            }
            let result = if runtime_builtins::requires_owned_native_call(symbol) {
                runtime_builtins::call_native_owned_symbol(symbol, arguments, &declarations)
                    .expect("exported owned string method")
            } else if let Some(result) = runtime_builtins::call_native_context_symbol_with_services(
                symbol,
                &arguments,
                &declarations,
                Default::default(),
                &mut |_, _, _, _| -> Result<Option<Value>, String> { Ok(None) },
            ) {
                result.map_err(|error| match error {
                    runtime_builtins::NativeCallError::Bridge(message)
                    | runtime_builtins::NativeCallError::Callback(message) => message,
                })
            } else {
                call(symbol, arguments)
            };
            assert!(result.is_ok(), "{owner}::{}: {result:?}", method.name);
        }
    }
}

#[test]
fn declared_string_default_is_a_receiverless_non_copy_factory() {
    let method = builtin("string").unwrap().member("default").unwrap();
    assert_eq!(method.trait_name, Some("Default"));
    assert_eq!(method.receiver, None);
    assert!(method.signature.unwrap().parameters.is_empty());
    let symbol = method.native_symbol.unwrap();
    let first = call(symbol, vec![]).unwrap();
    let second = call(symbol, vec![]).unwrap();
    for value in [&first, &second] {
        assert_eq!(
            rils_execution::Type::of_value(value),
            Some(rils_execution::Type::String)
        );
        assert!(!value.is_copy());
        assert_eq!(value.get_cloned::<String>().as_deref(), Ok(""));
    }
    let Value::Native(object) = &first else {
        panic!("default string must use its native declaration");
    };
    object
        .with_mut::<rils_stdlib::stdlib::string::String, _>(|value| {
            *value = String::from("first").into();
        })
        .unwrap();
    assert_eq!(first.get_cloned::<String>().as_deref(), Ok("first"));
    assert_eq!(second.get_cloned::<String>().as_deref(), Ok(""));

    let error = call(symbol, vec![string("unexpected")]).unwrap_err();
    assert!(error.contains("expects 0"), "{error}");
}

#[test]
fn string_native_methods_preserve_unicode_and_optional_results() {
    assert_eq!(
        call("core::str::str::len", vec![Value::from_static_str("é")]),
        Ok(Value::from(rils_execution::value::native_usize(2)))
    );
    assert_eq!(
        call(
            "core::str::str::to_uppercase",
            vec![Value::from_static_str("é")]
        ),
        Ok(string("É"))
    );
    let trimmed = call("core::str::str::trim", vec![Value::from_static_str(" é ")]).unwrap();
    assert_eq!(trimmed.get_cloned::<String>().as_deref(), Ok("é"));
    assert!(trimmed.as_reference().is_some_and(|r| r.is_str_slice()));
    let found = call(
        "core::str::str::find",
        vec![Value::from_static_str("éé"), Value::from_static_str("é")],
    )
    .unwrap();
    let Value::Dynamic(object) = &found else {
        panic!("string find must return native Option<usize>");
    };
    assert!(object.is_inline());
    assert_eq!(
        object.descriptor().layout().rils_type(),
        &rils_execution::Type::Option(Box::new(rils_execution::Type::USIZE))
    );
    assert_eq!(
        found
            .with_native_view(|view| view.option_item()?.with_rust::<usize, _>(|value| *value))
            .unwrap()
            .unwrap(),
        0
    );
}
