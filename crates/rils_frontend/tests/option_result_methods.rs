use rils_frontend::analysis::analyze;

fn diagnostics(source: &str) -> Vec<String> {
    analyze(source)
        .unwrap()
        .diagnostics
        .into_iter()
        .map(|d| d.message)
        .collect()
}

#[test]
fn accepts_valid_option_and_result_helper_methods() {
    let source = r#"
        #[derive(Default, Clone)]
        struct Config { value: i32 }

        fn to_i64(x: i32) -> i64 { i64::from(x) }
        fn make_default() -> i64 { 0i64 }
        fn make_err() -> string { "missing".to_string() }
        fn recover_err(e: string) -> i32 { i32::try_from(e.len()).unwrap() }
        fn len_ref(s: &string) -> usize { s.len() }
        fn is_positive(x: i32) -> bool { x > 0 }
        fn is_non_empty(s: &string) -> bool { !s.is_empty() }

        fn run() {
            let msg = "custom error".to_string();
            let a = Some(1i32).expect("present");
            let b = Some(2i32).expect(&msg);
            let r_ok: Result<i32, string> = Ok(3);
            let c = r_ok.expect("ok");
            let r_err: Result<i32, string> = Err("err".to_string());
            let d = r_err.expect_err(&msg);

            let mut opt_s = Some("hello".to_string());
            {
                let r: Option<&string> = opt_s.as_ref();
                let n: Option<usize> = r.map(len_ref);
                let _ = n;
            }
            {
                let m: Option<&mut string> = opt_s.as_mut();
                if let Some(s) = m {
                    s.push_str("!");
                }
            }
            let _ = opt_s.as_ref().is_some_and(is_non_empty);
            let cloned_opt: Option<string> = opt_s.as_ref().cloned();

            let opt_num = Some(7i32);
            let copied_opt: Option<i32> = opt_num.as_ref().copied();
            let mapped_i64: i64 = Some(1).map_or(0, to_i64);
            let mapped_else: i64 = Some(1).map_or_else(make_default, to_i64);
            let res_from_none: Result<i32, &str> = None.ok_or("bad");
            let res_from_none_else: Result<i32, string> = None.ok_or_else(make_err);
            let zipped: Option<(i64, &str)> = Some(1).zip(Some("x"));
            let pred_opt: bool = Some(5).is_some_and(is_positive);

            let none_cfg: Option<Config> = None;
            let cfg: Config = none_cfg.unwrap_or_default();
            let nested_opt: Option<Option<i32>> = Some(Some(9));
            let flat_opt: Option<i32> = nested_opt.flatten();
            let opt_res: Option<Result<i32, string>> = Some(Ok(4));
            let trans_opt: Result<Option<i32>, string> = opt_res.transpose();

            let mut res_s: Result<string, string> = Ok("ok".to_string());
            {
                let rr: Result<&string, &string> = res_s.as_ref();
                let _ = rr.cloned();
            }
            {
                if let Ok(s) = res_s.as_mut() {
                    s.push_str("?");
                }
            }
            let r_uoe: i32 = Err("abcd".to_string()).unwrap_or_else(recover_err);
            let r_def: Config = Err("bad".to_string()).unwrap_or_default();
            let r_nested: Result<Result<i32, string>, string> = Ok(Ok(11));
            let r_flat: Result<i32, string> = r_nested.flatten();
            let r_opt: Result<Option<i32>, string> = Ok(Some(12));
            let r_trans: Option<Result<i32, string>> = r_opt.transpose();

            let _ = (
                a, b, c, d, cloned_opt, copied_opt, mapped_i64, mapped_else,
                res_from_none, res_from_none_else, zipped, pred_opt, cfg,
                flat_opt, trans_opt, r_uoe, r_def, r_flat, r_trans,
            );
        }
    "#;
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
}

#[test]
fn rejects_owned_string_for_expect_and_expect_err() {
    for (label, source) in [
        (
            "Option::expect owned string",
            r#"fn f() { let x = Some(1); let _ = x.expect("bad".to_string()); }"#,
        ),
        (
            "Result::expect owned string",
            r#"fn f() { let x: Result<i32, string> = Ok(1); let _ = x.expect("bad".to_string()); }"#,
        ),
        (
            "Result::expect_err owned string",
            r#"fn f() { let x: Result<i32, string> = Err("e".to_string()); let _ = x.expect_err("bad".to_string()); }"#,
        ),
    ] {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected diagnostic rejecting owned `string` for `&str`"
        );
    }
}

#[test]
fn rejects_trait_bound_and_specialization_violations() {
    let cases = [
        (
            "Option::unwrap_or_default without Default",
            "struct NoDefault { x: i32 } fn f(o: Option<NoDefault>) -> NoDefault { o.unwrap_or_default() }",
            "Default",
        ),
        (
            "Result::unwrap_or_default without Default",
            "struct NoDefault { x: i32 } fn f(r: Result<NoDefault, i32>) -> NoDefault { r.unwrap_or_default() }",
            "Default",
        ),
        (
            "Option::copied without Copy",
            "struct NoCopy { s: string } fn f(x: &NoCopy) -> Option<NoCopy> { Some(x).copied() }",
            "Copy",
        ),
        (
            "Result::copied without Copy",
            "struct NoCopy { s: string } fn f(x: &NoCopy) -> Result<NoCopy, i32> { let r: Result<&NoCopy, i32> = Ok(x); r.copied() }",
            "Copy",
        ),
        (
            "Option::cloned without Clone",
            "struct NoClone { x: i32 } fn f(x: &NoClone) -> Option<NoClone> { Some(x).cloned() }",
            "Clone",
        ),
        (
            "Result::cloned without Clone",
            "struct NoClone { x: i32 } fn f(x: &NoClone) -> Result<NoClone, i32> { let r: Result<&NoClone, i32> = Ok(x); r.cloned() }",
            "Clone",
        ),
        (
            "Option::map_or mismatched U across arguments",
            "fn to_str(x: i32) -> string { format!(\"{}\", x) } fn f() { let _ = Some(1).map_or(0i32, to_str); }",
            "string",
        ),
    ];
    for (label, source, expected_fragment) in cases {
        let errors = diagnostics(source);
        assert!(
            errors.iter().any(|m| m.contains(expected_fragment)),
            "{label}: expected diagnostic containing `{expected_fragment}`, got {errors:?}"
        );
    }

    // Specialized receiver mismatches (no method on unspecialized receiver).
    for (label, source) in [
        (
            "Option<i32>::flatten",
            "fn f() { let _ = Some(1).flatten(); }",
        ),
        (
            "Result<Result<i32, string>, i32>::flatten",
            "fn f(r: Result<Result<i32, string>, i32>) { let _ = r.flatten(); }",
        ),
        (
            "Option<i32>::transpose",
            "fn f() { let _ = Some(1).transpose(); }",
        ),
        (
            "Result<i32, string>::transpose",
            "fn f(r: Result<i32, string>) { let _ = r.transpose(); }",
        ),
        (
            "Option<i32>::copied",
            "fn f() { let _ = Some(1).copied(); }",
        ),
    ] {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected error on unspecialized receiver"
        );
    }
}

#[test]
fn enforces_borrow_escape_mutability_aliasing_and_fn_once_rules() {
    let cases = [
        (
            "as_ref escaping local option",
            "fn bad() -> Option<&i32> { let x = Some(1); x.as_ref() }",
        ),
        (
            "as_mut escaping local option",
            "fn bad() -> Option<&mut i32> { let mut x = Some(1); x.as_mut() }",
        ),
        (
            "as_ref escaping local result",
            "fn bad() -> Result<&i32, &i32> { let x: Result<i32, i32> = Ok(1); x.as_ref() }",
        ),
        (
            "as_ref on temporary rvalue stored in binding",
            "fn bad() { let r = Some(1).as_ref(); let _ = r; }",
        ),
        (
            "as_ref on temporary rvalue returned",
            "fn bad() -> Option<&i32> { Some(1).as_ref() }",
        ),
        (
            "as_mut on immutable option",
            "fn bad() { let x = Some(1); let _ = x.as_mut(); }",
        ),
        (
            "as_mut on immutable result",
            "fn bad() { let x: Result<i32, i32> = Ok(1); let _ = x.as_mut(); }",
        ),
        (
            "moving option while as_ref borrow is live",
            r#"fn bad() { let x = Some("a".to_string()); let r = x.as_ref(); let y = x; let _ = (r, y); }"#,
        ),
        (
            "overlapping as_mut and as_ref borrows",
            "fn bad() { let mut x = Some(1); let m = x.as_mut(); let r = x.as_ref(); let _ = (m, r); }",
        ),
        (
            "reusing consumed FnOnce closure with unwrap_or_else",
            r#"
                fn bad() {
                    let owned = "hi".to_string();
                    fn take_owned() -> string { owned }
                    let a: Option<string> = None;
                    let b: Option<string> = None;
                    let _ = a.unwrap_or_else(take_owned);
                    let _ = b.unwrap_or_else(take_owned);
                }
            "#,
        ),
    ];
    for (label, source) in cases {
        let errors = diagnostics(source);
        assert!(
            !errors.is_empty(),
            "{label}: expected ownership/borrow/FnOnce diagnostic, got none"
        );
    }
}
