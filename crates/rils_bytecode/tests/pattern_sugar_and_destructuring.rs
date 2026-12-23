use rils_bytecode::{BytecodeModule, compile};

#[test]
fn pattern_sugar_and_destructuring_match_across_interpreter_and_vm() {
    let source = include_str!("fixtures/pattern_sugar_and_destructuring.rils");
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
fn pattern_sugar_and_destructuring_reject_invalid_cases_across_backends() {
    let cases = [
        (
            "refutable let",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                let Some(x) = opt;
                x
            }
            f(Some(1))
            "#,
        ),
        (
            "refutable for",
            r#"
            fn f() {
                for Some(x) in [Some(1), None] {
                    let _ = x;
                }
            }
            f()
            "#,
        ),
        (
            "non-diverging let else",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                let Some(x) = opt else {
                    1
                };
                x
            }
            f(None)
            "#,
        ),
        (
            "assign to immutable pattern binding",
            r#"
            fn f() -> i32 {
                let (a, _b) = (1, 2);
                a = 3;
                a
            }
            f()
            "#,
        ),
        (
            "mutability mismatch in or pattern",
            r#"
            fn f(res: Result<i32, i32>) -> i32 {
                match res {
                    Ok(mut x) | Err(x) => x,
                }
            }
            f(Ok(1))
            "#,
        ),
        (
            "pattern binding not visible in let else block",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                let Some(x) = opt else {
                    return x;
                };
                x
            }
            f(None)
            "#,
        ),
    ];

    for (label, source) in cases {
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter should reject `{label}`"
        );
        assert!(
            compile(source).is_err(),
            "bytecode compiler should reject `{label}`"
        );
    }
}
