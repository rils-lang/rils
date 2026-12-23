use rils_frontend::{analysis::analyze_program, lex, parse};

fn diagnostics(source: &str) -> Vec<String> {
    let program = parse(lex(source).unwrap()).unwrap();
    analyze_program(&program)
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn frontend_accepts_pattern_sugar_destructuring_and_nll() {
    let source = include_str!("fixtures/pattern_sugar_and_destructuring.rils");
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn frontend_reports_pattern_sugar_and_destructuring_errors() {
    let cases = [
        (
            "refutable Option in let",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                let Some(x) = opt;
                x
            }
            "#,
            "refutable pattern in local binding: None not covered",
        ),
        (
            "refutable None in let",
            r#"
            fn f(opt: Option<i32>) {
                let None = opt;
            }
            "#,
            "refutable pattern in local binding: Some(_) not covered",
        ),
        (
            "refutable tuple literal in let",
            r#"
            fn f(pair: (i32, i32)) -> i32 {
                let (a, 1) = pair;
                a
            }
            "#,
            "refutable pattern in local binding: (_, _) not covered",
        ),
        (
            "refutable scalar literal in let",
            r#"
            fn f(x: i32) {
                let 1 = x;
            }
            "#,
            "refutable pattern in local binding: `_` not covered",
        ),
        (
            "refutable pattern in for loop",
            r#"
            fn f(items: [Option<i32>; 2]) {
                for Some(x) in items {
                    let _ = x;
                }
            }
            "#,
            "refutable pattern in for loop: None not covered",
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
            "#,
            "`else` clause of `let...else` does not diverge",
        ),
        (
            "or pattern mutability mismatch",
            r#"
            fn f(res: Result<i32, i32>) -> i32 {
                match res {
                    Ok(mut x) | Err(x) => x,
                }
            }
            "#,
            "mutability",
        ),
        (
            "assign to immutable destructured binding",
            r#"
            fn f() {
                let (a, _b) = (1, 2);
                a = 3;
            }
            "#,
            "cannot assign to immutable variable `a`",
        ),
        (
            "pattern binding not in scope inside let else",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                let Some(x) = opt else {
                    return x;
                };
                x
            }
            "#,
            "undefined name `x`",
        ),
        (
            "local reference cannot be returned through destructuring",
            r#"
            fn bad() -> &i32 {
                let local = 1;
                let (r, _) = (&local, 2);
                r
            }
            "#,
            "references cannot be returned",
        ),
        (
            "global destructuring cannot store local reference",
            r#"
            let local = 1;
            let (r, _) = (&local, 2);
            "#,
            "references cannot be stored in global bindings",
        ),
        (
            "while let scrutinee moves non-Copy value",
            r#"
            fn f(opt: Option<string>) {
                while let Some(_s) = opt {
                    break;
                }
                let _ = opt;
            }
            "#,
            "use of moved value `opt`",
        ),
        (
            "private field in let destructuring",
            r#"
            mod m {
                pub struct Secret {
                    pub ok: i32,
                    hidden: i32,
                }
                pub fn make() -> Secret { Secret { ok: 1, hidden: 2 } }
            }
            fn f() -> i32 {
                let m::Secret { ok, hidden } = m::make();
                ok + hidden
            }
            "#,
            "field `hidden`",
        ),
        (
            "if let branch type mismatch",
            r#"
            fn f(opt: Option<i32>) -> i32 {
                if let Some(x) = opt { x } else { "bad" }
            }
            "#,
            "if branch expects",
        ),
        (
            "FnOnce extracted in let else called twice",
            r#"
            enum Action<F: FnOnce<(), string>> { Run(F), Idle }
            fn f(a: Action<fn() -> string>) -> string {
                let Action::Run(func) = a else {
                    return "idle".to_string();
                };
                let _ = func();
                func()
            }
            "#,
            "FnOnce",
        ),
    ];

    for (label, source, needle) in cases {
        let errors = diagnostics(source);
        assert!(
            errors.iter().any(|message| message.contains(needle)),
            "case `{label}` expected diagnostic containing `{needle}`, got {errors:?}"
        );
    }
}
