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
            call("core::string::string::len", vec![receiver.clone()])
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            7
        );
        assert!(
            call(
                "core::string::string::contains",
                vec![receiver.clone(), string("é")]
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
            call("core::string::string::len", vec![reference.clone()])
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            7
        );
        assert_eq!(reference.get_cloned::<String>().unwrap(), "éclair");
        let _writing = slot.borrow_mut();
        let error = call("core::string::string::len", vec![reference.clone()]).unwrap_err();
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
fn shared_receiver_methods_consume_owned_pattern_arguments() {
    let member = rils_builtins::builtin_member("string", "contains").unwrap();
    assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Shared));
    assert_eq!(member.signature.unwrap().parameters.len(), 1);
    assert!(
        runtime_builtins::call_native_symbol("core::string::string::contains", &[])
            .unwrap()
            .unwrap_err()
            .contains("owned argument frame")
    );
    let receiver = string("abcdef");
    let pattern = string("bcd");
    let error = call(
        "core::string::string::contains",
        vec![receiver.clone(), pattern.clone()],
    )
    .unwrap_err();
    assert!(error.contains("shared"), "{error}");
    assert!(
        call(
            "core::string::string::contains",
            vec![receiver.clone(), pattern]
        )
        .unwrap()
        .get_cloned::<bool>()
        .unwrap()
    );
    assert_eq!(receiver.get_cloned::<String>().unwrap(), "abcdef");
}

#[test]
fn all_string_members_have_native_bindings() {
    let declaration = builtin("string").unwrap();
    let Value::Native(receiver) = string(" abc abc ") else {
        panic!("string receiver must use native storage");
    };
    for method in declaration.members {
        let symbol = method.native_symbol.unwrap();
        let signature = method.signature.unwrap();
        let mut arguments = Vec::new();
        if method.receiver.is_some() {
            if !runtime_builtins::requires_owned_native_call(symbol) {
                assert!(receiver.descriptor().has_method(symbol));
            }
            arguments.push(string(" abc abc "));
        }
        for parameter in signature.parameters {
            arguments.push(match parameter {
                TypePattern::Usize => Value::from(rils_execution::value::native_usize(2)),
                _ => string("abc"),
            });
        }
        let result = if runtime_builtins::requires_owned_native_call(symbol) {
            runtime_builtins::call_native_owned_symbol(
                symbol,
                arguments,
                &runtime_builtins::NativeOwnedContext::default(),
            )
            .expect("exported owned string method")
        } else {
            call(symbol, arguments)
        };
        assert!(result.is_ok(), "{}: {result:?}", method.name);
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
        call("core::string::string::len", vec![string("é")]),
        Ok(Value::from(rils_execution::value::native_usize(2)))
    );
    assert_eq!(
        call("core::string::string::to_uppercase", vec![string("é")]),
        Ok(string("É"))
    );
    assert_eq!(
        call("core::string::string::trim", vec![string(" é ")]),
        Ok(string("é"))
    );
    assert!(matches!(
        call("core::string::string::trim", vec![string(" é ")]).unwrap(),
        Value::Native(_)
    ));
    let found = call(
        "core::string::string::find",
        vec![string("éé"), string("é")],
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
