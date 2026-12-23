use rils::{Value, compile, eval_value};

#[test]
fn numeric_and_string_defaults_match_native_trait_registrations() {
    for (ty, zero) in [
        ("i8", "0i8"),
        ("i16", "0i16"),
        ("i32", "0i32"),
        ("i64", "0i64"),
        ("i128", "0i128"),
        ("isize", "0isize"),
        ("u8", "0u8"),
        ("u16", "0u16"),
        ("u32", "0u32"),
        ("u64", "0u64"),
        ("u128", "0u128"),
        ("usize", "0usize"),
        ("f32", "0.0f32"),
        ("f64", "0.0f64"),
        ("string", "\"\""),
    ] {
        let source = format!("<{} as Default>::default() == {zero}", ty);
        assert_eq!(
            eval_value(&source).unwrap(),
            Value::from(rils::value::native_bool(true)),
            "{source}"
        );
        assert_eq!(
            compile(&source).unwrap().execute_value().unwrap(),
            Value::from(rils::value::native_bool(true)),
            "{source}"
        );
    }
}

#[test]
fn integer_and_string_keys_work_and_float_keys_are_rejected() {
    let source = r#"
        let mut integers: HashSet<i32> = HashSet::new();
        let mut strings: HashSet<string> = HashSet::new();
        integers.insert(42);
        strings.insert("answer".to_string());
        let integer = 42;
        let text = "answer".to_string();
        integers.contains(&integer) && strings.contains(&text)
    "#;
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );

    for ty in ["f32", "f64"] {
        let source =
            format!("let mut values: HashSet<{ty}> = HashSet::new(); values.insert(1.0{ty});");
        assert!(compile(&source).is_err(), "{source}");
        assert!(eval_value(&source).is_err(), "{source}");
    }
}

#[test]
fn clone_trait_path_call_matches_interpreter_and_vm() {
    let source = include_str!("fixtures/trait_path_clone.rils");
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
}
