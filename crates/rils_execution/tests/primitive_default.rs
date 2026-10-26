use rils_execution::{
    Type, Value,
    runtime_builtins::{NativeOwnedContext, call_native_constructor_symbol},
};

#[test]
fn primitive_factories_preserve_raw_payloads_and_reject_invalid_calls() {
    let context = NativeOwnedContext::default();
    for (name, ty) in [
        ("bool", Type::Bool),
        ("char", Type::Char),
        ("()", Type::Unit),
    ] {
        let symbol = rils_builtins::builtin(name)
            .unwrap()
            .member("default")
            .unwrap()
            .native_symbol
            .unwrap();
        let value = call_native_constructor_symbol(symbol, vec![], &context, Some(&ty))
            .unwrap()
            .unwrap();
        assert_eq!(Type::of_value(&value), Some(ty.clone()));
        match ty {
            Type::Bool => assert_eq!(value.get_cloned::<bool>(), Ok(false)),
            Type::Char => assert_eq!(value.get_cloned::<char>(), Ok('\0')),
            Type::Unit => assert!(value.is_unit()),
            _ => unreachable!(),
        }
        for expected in [
            None,
            Some(Type::Unknown),
            Some(Type::I32),
            Some(Type::named(name)),
            Some(Type::Variable("T".into())),
            Some(Type::Reference {
                mutable: false,
                inner: Box::new(ty.clone()),
            }),
        ] {
            assert!(
                call_native_constructor_symbol(symbol, vec![], &context, expected.as_ref())
                    .unwrap()
                    .is_err(),
                "{name}: {expected:?}"
            );
        }
        assert!(
            call_native_constructor_symbol(
                symbol,
                vec![Value::from(rils_execution::value::native_unit())],
                &context,
                Some(&ty)
            )
            .unwrap()
            .is_err()
        );
    }
}
