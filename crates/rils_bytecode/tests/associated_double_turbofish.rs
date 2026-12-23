use rils_bytecode::{BytecodeModule, compile};

#[test]
fn dual_owner_and_method_turbofish_matches_across_interpreter_and_vm() {
    let source = include_str!("fixtures/associated_double_turbofish.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn dual_turbofish_invalid_arity_and_bounds_fail_in_both_backends() {
    let cases = [
        r#"
        struct Boxed<T> { value: T }
        impl<T: Default> Boxed<T> {
            fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
        }
        Boxed::<i32, bool>::make::<char>()
        "#,
        r#"
        struct Boxed<T> { value: T }
        impl<T: Default> Boxed<T> {
            fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
        }
        Boxed::<i32>::make::<bool, char>()
        "#,
        r#"
        struct NoDefault { value: i32 }
        struct Boxed<T> { value: T }
        impl<T: Default> Boxed<T> {
            fn make<U: Default>() -> (T, U) { (T::default(), U::default()) }
        }
        Boxed::<i32>::make::<NoDefault>()
        "#,
        r#"
        struct NoCopy { label: string }
        struct Boxed<T> { value: T }
        impl<T: Copy> Boxed<T> {
            fn make<U: Default>() -> U { U::default() }
        }
        Boxed::<NoCopy>::make::<bool>()
        "#,
        r#"
        struct Plain {}
        impl Plain {
            fn make<U: Default>() -> U { U::default() }
        }
        Plain::<i32>::make::<bool>()
        "#,
    ];

    for source in cases {
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter should reject:\n{source}"
        );
        assert!(
            compile(source).is_err(),
            "compiler should reject:\n{source}"
        );
    }
}
