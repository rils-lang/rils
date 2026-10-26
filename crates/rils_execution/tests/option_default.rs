use rils_execution::{
    Type, Value,
    runtime_builtins::{NativeOwnedContext, call_native_constructor_symbol},
};

fn symbol() -> &'static str {
    rils_builtins::builtin("Option")
        .unwrap()
        .member("default")
        .unwrap()
        .native_symbol
        .unwrap()
}

#[test]
fn option_factory_preserves_its_item_type_without_requiring_item_default() {
    let context = NativeOwnedContext::default();
    for item in [
        Type::I32,
        Type::String,
        Type::function(vec![Type::I32], Type::I32),
        Type::Result(Box::new(Type::String), Box::new(Type::I32)),
        Type::Option(Box::new(Type::String)),
    ] {
        let ty = Type::Option(Box::new(item));
        let value = call_native_constructor_symbol(symbol(), vec![], &context, Some(&ty))
            .unwrap()
            .unwrap();
        assert_eq!(Type::of_value(&value), Some(ty));
        let is_none = rils_builtins::builtin("Option")
            .unwrap()
            .member("is_none")
            .unwrap()
            .native_symbol
            .unwrap();
        assert_eq!(
            rils_execution::runtime_builtins::call_native_symbol(is_none, &[value])
                .unwrap()
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
    }
}

#[test]
fn option_factory_rejects_incomplete_or_unrelated_witnesses_and_arguments() {
    let context = NativeOwnedContext::default();
    for expected in [
        None,
        Some(Type::Unknown),
        Some(Type::I32),
        Some(Type::Option(Box::new(Type::Unknown))),
        Some(Type::Option(Box::new(Type::Variable("T".into())))),
        Some(Type::Result(Box::new(Type::I32), Box::new(Type::String))),
        Some(Type::Named {
            name: "Option".into(),
            arguments: vec![Type::I32],
        }),
        Some(Type::Named {
            name: "foreign::Option".into(),
            arguments: vec![Type::I32],
        }),
        Some(Type::Reference {
            mutable: false,
            inner: Box::new(Type::Option(Box::new(Type::I32))),
        }),
    ] {
        assert!(
            call_native_constructor_symbol(symbol(), vec![], &context, expected.as_ref())
                .unwrap()
                .is_err(),
            "{expected:?}"
        );
    }
    let ty = Type::Option(Box::new(Type::I32));
    let argument = Value::from(rils_execution::value::native_i32(1));
    assert!(
        call_native_constructor_symbol(symbol(), vec![argument], &context, Some(&ty))
            .unwrap()
            .is_err()
    );
}
