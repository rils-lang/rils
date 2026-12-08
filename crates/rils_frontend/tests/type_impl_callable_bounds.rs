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
fn frontend_accepts_type_and_impl_level_callable_bounds() {
    let source = include_str!("fixtures/type_impl_callable_bounds.rils");
    let errors = diagnostics(source);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn frontend_reports_type_and_impl_callable_bound_errors() {
    let cases = [
        (
            "type annotation signature mismatch",
            r#"
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn take(_r: Runner<i32>) {}
            "#,
            "Fn",
        ),
        (
            "alias signature mismatch",
            r#"
            struct BoxedFn<F> { func: F }
            type SharedBox<F: Fn<(i32,), i32>> = BoxedFn<F>;
            fn take(_b: SharedBox<fn(bool) -> i32>) {}
            "#,
            "Fn",
        ),
        (
            "FnOnce passed to Fn struct",
            r#"
            struct Runner<F: Fn<(i32,), i32>> { func: F }
            fn make_once(text: string) -> fn(i32) -> i32 {
                fn consume(x: i32) -> i32 { let moved = text; x + moved.len() as i32 }
                consume
            }
            let _ = Runner { func: make_once("hi".to_string()) };
            "#,
            "capture capability",
        ),
        (
            "FnOnce passed to Fn impl method",
            r#"
            struct BoxedFn<F> { func: F }
            impl<F: Fn<(i32,), i32>> BoxedFn<F> {
                fn twice(&self, x: i32) -> i32 { (self.func)(x) + (self.func)(x) }
            }
            fn make_once(text: string) -> fn(i32) -> i32 {
                fn consume(x: i32) -> i32 { let moved = text; x + moved.len() as i32 }
                consume
            }
            let b = BoxedFn { func: make_once("hi".to_string()) };
            let _ = b.twice(1);
            "#,
            "capture capability",
        ),
        (
            "FnOnce enum pattern binding called twice",
            r#"
            enum Action<F: FnOnce<(), string>> { Pending(F), Done(string) }
            fn bad(a: Action<fn() -> string>) -> string {
                match a {
                    Action::Pending(f) => {
                        let _ = f();
                        f()
                    }
                    Action::Done(s) => s,
                }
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
