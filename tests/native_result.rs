use rils::{BytecodeModule, Value, compile, eval_value};

#[test]
fn consuming_result_methods_move_non_copy_native_payloads() {
    for source in [
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<Vec<string>, string> = Ok(items);
            let mut recovered = value.unwrap(); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<Vec<string>, string> = Ok(items);
            let mut recovered = value.unwrap_or(Vec::new()); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<Vec<string>, string> = Ok(items);
            let mut recovered = value.expect("missing"); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<i32, Vec<string>> = Err(items);
            let mut recovered = value.unwrap_err(); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<i32, Vec<string>> = Err(items);
            let mut recovered = value.expect_err("missing"); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<Vec<string>, string> = Ok(items);
            let mut recovered = value.ok().unwrap(); recovered.pop().unwrap()"#,
        r#"let mut items: Vec<string> = Vec::new(); items.push("first".to_string());
            let value: Result<i32, Vec<string>> = Err(items);
            let mut recovered = value.err().unwrap(); recovered.pop().unwrap()"#,
    ] {
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            eval_value(source).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(
                value.get_cloned::<String>().ok().as_deref(),
                Some("first"),
                "{source}"
            );
        }
    }
}

#[test]
fn concrete_results_use_native_layout_in_both_backends() {
    for (source, expected, debug) in [
        (
            "let result: Result<i32, string> = Ok(7); result",
            "Ok(7)",
            "Ok(7)",
        ),
        (
            "let result: Result<i32, string> = Err(\"failed\".to_string()); result",
            "Err(failed)",
            "Err(\"failed\")",
        ),
    ] {
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            eval_value(source).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.to_string(), expected);
            assert_eq!(format!("{value:?}"), debug);
            assert!(
                value
                    .with_native_view(|view| view.variant_index())
                    .unwrap()
                    .is_ok()
            );
            let Value::Dynamic(object) = value else {
                panic!("concrete Result must have native storage");
            };
            assert_eq!(
                object.descriptor().layout().rils_type().to_string(),
                "Result<i32, string>"
            );
        }
    }
}

#[test]
fn native_results_keep_pattern_and_method_behavior() {
    for source in [
        "let result: Result<i32, string> = Ok(7); result.unwrap()",
        "let result: Result<i32, string> = Ok(7); match result { Ok(value) => value, Err(_) => 0 }",
        "let value: Result<i32, string> = Ok(7); let copy = value.clone(); copy.unwrap()",
        "fn inner() -> Result<i32, string> { let value: Result<i32, string> = Ok(7); Ok(value?) } inner().unwrap()",
    ] {
        assert_eq!(
            eval_value(source).unwrap(),
            Value::from(rils::value::native_i32(7))
        );
        assert_eq!(
            compile(source).unwrap().execute_value().unwrap(),
            Value::from(rils::value::native_i32(7))
        );
    }
}

#[test]
fn concrete_result_error_paths_match_across_backends() {
    for source in [
        "let value: Result<i32, string> = Err(\"missing\".to_string()); value.unwrap_or(7)",
        "let value: Result<i32, string> = Err(\"missing\".to_string()); match value { Ok(number) => number, Err(_) => 7 }",
        "fn inner() -> Result<i32, string> { let value: Result<i32, string> = Err(\"missing\".to_string()); Ok(value?) } match inner() { Ok(_) => 0, Err(_) => 7 }",
    ] {
        assert_eq!(
            eval_value(source).unwrap(),
            Value::from(rils::value::native_i32(7))
        );
        assert_eq!(
            compile(source).unwrap().execute_value().unwrap(),
            Value::from(rils::value::native_i32(7))
        );
    }
}

#[test]
fn copy_composite_result_payload_uses_native_layout() {
    let source = "let value: Result<Option<i32>, string> = Ok(Some(7)); value";
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        eval_value(source).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.to_string(), "Ok(Some(7))");
        let Value::Dynamic(object) = value else {
            panic!("Result<Option<i32>, string> must use native storage");
        };
        assert_eq!(
            object.descriptor().layout().rils_type().to_string(),
            "Result<Option<i32>, string>"
        );
    }
}

#[test]
fn noncopy_composite_result_payload_uses_native_layout() {
    for (source, expected) in [
        (
            "let value: Result<Option<string>, string> = Ok(Some(\"hello\".to_string())); value",
            "Ok(Some(hello))",
        ),
        (
            "let value: Result<Option<string>, string> = Err(\"failure\".to_string()); value",
            "Err(failure)",
        ),
    ] {
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            eval_value(source).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.to_string(), expected);
            assert!(matches!(value, Value::Dynamic(_)));
            assert_eq!(value.clone_owned().unwrap().to_string(), expected);
        }
    }
}

#[test]
fn try_operator_rejects_mismatched_carriers_and_invalid_uses_across_backends() {
    for (label, source, expected_fragment) in [
        (
            "Result::Ok in Option function",
            r#"
                fn test() -> Option<()> {
                    let value = Result::<(), ()>::Ok(());
                    let inner = value?;
                    Some(inner)
                }
                test()
            "#,
            "can only be used on `Result` in a function that returns `Result`, found return type `Option<()>`",
        ),
        (
            "Result::Err in Option function",
            r#"
                fn test() -> Option<()> {
                    let value = Result::<(), ()>::Err(());
                    let _ = value?;
                    Some(())
                }
                test()
            "#,
            "can only be used on `Result` in a function that returns `Result`, found return type `Option<()>`",
        ),
        (
            "Option::Some in Result function",
            r#"
                fn test() -> Result<(), ()> {
                    let value = Some(());
                    let _ = value?;
                    Ok(())
                }
                test()
            "#,
            "can only be used on `Option` in a function that returns `Option`, found return type `Result<(), ()>`",
        ),
        (
            "Option::None in Result function",
            r#"
                fn test() -> Result<(), ()> {
                    let value: Option<()> = None;
                    let _ = value?;
                    Ok(())
                }
                test()
            "#,
            "can only be used on `Option` in a function that returns `Option`, found return type `Result<(), ()>`",
        ),
        (
            "Result in unit function",
            r#"
                fn test() -> () {
                    let value = Result::<(), ()>::Ok(());
                    let _ = value?;
                }
                test()
            "#,
            "can only be used on `Result` in a function that returns `Result`, found return type `()`",
        ),
        (
            "Option in i32 function",
            r#"
                fn test() -> i32 {
                    let value = Some(1);
                    value?
                }
                test()
            "#,
            "can only be used on `Option` in a function that returns `Option`, found return type `i32`",
        ),
        (
            "non-carrier operand",
            r#"
                fn test() -> Result<i32, string> {
                    let x = 42;
                    Ok(x?)
                }
                test()
            "#,
            "can only be applied to `Result` or `Option`, found `i32`",
        ),
        (
            "top-level try outside function",
            r#"
                let value = Result::<i32, string>::Ok(1);
                value?
            "#,
            "can only be used inside a function",
        ),
        (
            "Result in type-aliased Option function",
            r#"
                type MaybeUnit = Option<()>;
                fn test() -> MaybeUnit {
                    let value = Result::<(), ()>::Ok(());
                    let _ = value?;
                    Some(())
                }
                test()
            "#,
            "can only be used on `Result` in a function that returns `Result`, found return type `Option<()>`",
        ),
        (
            "Result in generic Option function",
            r#"
                fn test<T>() -> Option<T> {
                    let value = Result::<(), ()>::Ok(());
                    let _ = value?;
                    None
                }
                test::<i32>()
            "#,
            "can only be used on `Result` in a function that returns `Result`, found return type `Option<T>`",
        ),
    ] {
        let analysis = rils::analysis::analyze(source).expect("source parses");
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|d| d.message.contains(expected_fragment)),
            "{label}: expected analyzer diagnostic containing `{expected_fragment}`, got {:?}",
            analysis.diagnostics
        );
        let compile_err = compile(source)
            .err()
            .unwrap_or_else(|| panic!("{label}: compile should fail"));
        assert!(
            compile_err.to_string().contains(expected_fragment),
            "{label}: expected compile error containing `{expected_fragment}`, got `{compile_err}`"
        );
        let eval_err = eval_value(source).expect_err(&format!("{label}: eval should fail"));
        assert!(
            eval_err.to_string().contains(expected_fragment),
            "{label}: expected eval error containing `{expected_fragment}`, got `{eval_err}`"
        );
    }
}

#[test]
fn try_operator_supports_option_propagation_across_interpreter_vm_and_reloaded_bytecode() {
    let source = r#"
        fn parse_and_double(raw: Option<i32>) -> Option<i32> {
            let n = raw?;
            Some(n * 2)
        }

        fn greet(name: Option<string>) -> Option<string> {
            let text = name?;
            Some(format!("hi {}", text))
        }

        fn identity_opt<T>(value: Option<T>) -> Option<T> {
            let inner = value?;
            Some(inner)
        }

        fn inferred_opt(a: Option<i32>, b: Option<i32>) {
            let x = a?;
            let y = b?;
            Some(x + y)
        }

        let r1 = parse_and_double(Some(21));
        let r2 = parse_and_double(None);
        let r3 = greet(Some("rils".to_string()));
        let r4 = greet(None);
        let r5 = identity_opt(Some(7));
        let r6 = identity_opt::<i32>(None);
        let r7 = inferred_opt(Some(10), Some(32));
        let r8 = inferred_opt(Some(10), None);
        format!("{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", r1, r2, r3, r4, r5, r6, r7, r8)
    "#;
    let expected = "Some(42)|None|Some(\"hi rils\")|None|Some(7)|None|Some(42)|None";
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", eval_value(source).unwrap()),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.to_string(), expected, "mismatch in {backend}");
    }
}
