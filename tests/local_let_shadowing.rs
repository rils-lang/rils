use rils::{BytecodeModule, analysis::analyze, compile, eval_value};

fn assert_true_across_backends(name: &str, source: &str) {
    let analyzed =
        analyze(source).unwrap_or_else(|error| panic!("analyzer failed to parse {name}: {error}"));
    assert!(
        analyzed.diagnostics.is_empty(),
        "analyzer rejected {name}: {:?}",
        analyzed.diagnostics
    );

    let interpreted =
        eval_value(source).unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
    let bytes = compiled
        .to_bytes()
        .unwrap_or_else(|error| panic!("serialization failed for {name}: {error}"));
    let loaded = BytecodeModule::from_bytes(&bytes)
        .unwrap_or_else(|error| panic!("deserialization failed for {name}: {error}"));
    let vm_value = compiled
        .execute_value()
        .unwrap_or_else(|error| panic!("VM rejected {name}: {error}"));
    let loaded_value = loaded
        .execute_value()
        .unwrap_or_else(|error| panic!("loaded VM rejected {name}: {error}"));

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", vm_value),
        ("loaded", loaded_value),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name} ({backend})");
    }
}

fn assert_rejected_everywhere(name: &str, source: &str, expected_substring: &str) {
    let analyzed_messages: Vec<String> = match analyze(source) {
        Ok(doc) => doc.diagnostics.into_iter().map(|d| d.message).collect(),
        Err(err) => vec![err.to_string()],
    };
    assert!(
        analyzed_messages
            .iter()
            .any(|msg| msg.contains(expected_substring)),
        "analyzer diagnostic for {name} did not contain `{expected_substring}`: {analyzed_messages:?}"
    );
    let compile_err = compile(source)
        .err()
        .unwrap_or_else(|| panic!("compiler unexpectedly accepted {name}"));
    assert!(
        compile_err.to_string().contains(expected_substring),
        "compiler error for {name} did not contain `{expected_substring}`: {compile_err}"
    );
    let eval_err = eval_value(source)
        .err()
        .unwrap_or_else(|| panic!("interpreter unexpectedly accepted {name}"));
    assert!(
        eval_err.to_string().contains(expected_substring),
        "interpreter error for {name} did not contain `{expected_substring}`: {eval_err}"
    );
}

#[test]
fn same_scope_let_shadowing_works_across_backends() {
    assert_true_across_backends(
        "rebind with different type, self-reference, mutability, destructuring, and parameter",
        r#"
        fn transform(a: i32) -> bool {
            let a = a + 10;
            let mut a = a * 2;
            a = a + 1;
            let a = format!("v={}", a);
            let (a, b) = (a.len(), 7);
            let a = "aa";
            a == "aa" && b == 7
        }

        fn closure_param_shadow() -> bool {
            let f = |x: i32| {
                let x = x + 1;
                let x = format!("n={}", x);
                x
            };
            f(41) == "n=42"
        }

        let top = 1;
        let top = "aa";
        top == "aa" && transform(5) && closure_param_shadow()
        "#,
    );

    assert_true_across_backends(
        "shadowing preserves borrows, NLL release, and closure captures of prior bindings",
        r#"
        fn test() -> bool {
            // Borrow of shadowed binding stays valid while new binding has another type.
            let mut x = 10;
            let r = &mut x;
            let x = "shadowed";
            *r = 25;
            let mut_ok = *r == 25 && x == "shadowed";

            // Shadowing a borrower releases its loan via NLL so the target can be mutated again.
            let mut y = 1;
            let ry = &mut y;
            let ry = "other";
            y = 99;
            let nll_ok = y == 99 && ry == "other";

            // Closure captures the binding visible at closure creation, unaffected by later shadowing.
            let c = 7;
            let get_c = move || c;
            let c = "later";
            let closure_ok = get_c() == 7 && c == "later";

            // Non-Copy value moved into shadowing initializer.
            let s = "hello".to_string();
            let s = s + " world";
            let move_ok = s == "hello world";

            mut_ok && nll_ok && closure_ok && move_ok
        }
        test()
        "#,
    );
}

#[test]
fn same_scope_duplicate_declarations_and_borrow_conflicts_remain_rejected() {
    assert_rejected_everywhere(
        "duplicate const in same scope",
        r#"
        const A: i32 = 1;
        const A: i32 = 2;
        A
        "#,
        "already defined",
    );

    assert_rejected_everywhere(
        "duplicate struct in same scope",
        r#"
        struct S { x: i32 }
        struct S { y: i32 }
        1
        "#,
        "already defined",
    );

    let dup_fn = r#"
        fn f() -> i32 { 1 }
        fn f() -> i32 { 2 }
        f()
    "#;
    assert!(
        analyze(dup_fn)
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.message.contains("already defined")),
        "analyzer should reject duplicate function in same scope"
    );
    assert!(
        compile(dup_fn)
            .err()
            .expect("compiler should reject duplicate function in same scope")
            .to_string()
            .contains("already defined")
    );

    assert_rejected_everywhere(
        "duplicate parameter name",
        r#"
        fn f(a: i32, a: i32) -> i32 { a }
        f(1, 2)
        "#,
        "duplicate parameter",
    );

    assert_rejected_everywhere(
        "duplicate binding in same let pattern",
        r#"
        let (a, a) = (1, 2);
        a
        "#,
        "bound more than once",
    );

    assert_rejected_everywhere(
        "shadowing borrower while reborrow is still live keeps conflict check",
        r#"
        fn test() -> i32 {
            let mut x = 1;
            let r = &mut x;
            let r2 = &*r;
            let r = 99;
            x = 2;
            *r2 + r
        }
        test()
        "#,
        "borrowed",
    );
}
