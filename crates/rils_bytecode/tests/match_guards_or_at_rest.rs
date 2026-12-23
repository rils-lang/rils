use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::{
    Engine,
    analysis::{DiagnosticSeverity, analyze},
};

fn assert_backends(source: &str) {
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        Engine::new().eval_value(source).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
    }
}

#[test]
fn match_guards_or_at_and_rest_agree_across_interpreter_and_vm() {
    assert_backends(include_str!("fixtures/match_guards_or_at_rest.rils"));
}

#[test]
fn guards_or_at_and_rest_check_exhaustiveness_and_reachability() {
    // Guarded arm must NOT satisfy exhaustiveness on its own.
    let guarded_incomplete = analyze(
        "fn f(b: bool) -> i32 {
            match b {
                true if true => 1,
                false => 2,
            }
        }",
    )
    .unwrap();
    assert!(
        guarded_incomplete.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Error
                && d.message.contains("non-exhaustive match")
                && d.message.contains("true")
        }),
        "{:?}",
        guarded_incomplete.diagnostics
    );

    // Guarded arm after exhaustive unguarded coverage warns unreachable.
    let guarded_unreachable = analyze(
        "fn f(b: bool) -> i32 {
            match b {
                true | false => 1,
                x if x => 2,
            }
        }",
    )
    .unwrap();
    assert!(
        guarded_unreachable.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Warning && d.message.contains("unreachable match arm")
        }),
        "{:?}",
        guarded_unreachable.diagnostics
    );

    // Exhaustive with `Or`, `@`, and `..` without needing `_`.
    let exhaustive = analyze(
        "struct Pair { a: bool, b: i32 }
        fn f(p: Pair, arr: [bool; 3]) -> i32 {
            let x = match p {
                Pair { a: true | false, .. } => 1,
            };
            let y = match arr {
                [true, ..] => 1,
                _a @ [false, ..] => 2,
            };
            x + y
        }",
    )
    .unwrap();
    assert!(
        exhaustive.diagnostics.is_empty(),
        "{:?}",
        exhaustive.diagnostics
    );
}

#[test]
fn guards_or_at_and_rest_reject_invalid_cases_in_both_backends() {
    for (source, expected) in [
        (
            "fn f(x: i32) -> i32 { match x { n if n => n, _ => 0 } } f(1);",
            "match guard",
        ),
        (
            "fn take_s(s: string) -> bool { s.len() > 0 }
            fn f(opt: Option<string>) -> usize {
                match opt {
                    Some(s) if take_s(s) => 1,
                    Some(s) => s.len(),
                    None => 0,
                }
            }",
            "cannot move pattern binding `s` in a match guard",
        ),
        (
            "fn f(r: &mut i32) -> i32 {
                match r {
                    x if { *x = 1; true } => *x,
                    _ => 0,
                }
            }",
            "cannot mutably borrow or modify pattern binding `x` in a match guard",
        ),
        (
            "fn consume(s: string) -> bool { s.len() > 0 }
            fn f(n: i32, s: string) -> usize {
                match n {
                    1 if consume(s) => 1,
                    _ => s.len(),
                }
            }",
            "moved value `s`",
        ),
        (
            "fn f(opt: Option<i32>) -> i32 {
                match opt {
                    Some(x) | None => x,
                }
            }",
            "variable `x` is not bound in all patterns",
        ),
        (
            "fn f(p: (i32, i32)) -> i32 {
                match p {
                    (x, x) => x,
                }
            }",
            "identifier `x` is bound more than once in the same pattern",
        ),
        (
            "enum E { A(i32), B(bool) }
            fn f(e: E) -> i32 {
                match e {
                    E::A(x) | E::B(x) => 1,
                }
            }",
            "inconsistent types across pattern alternatives",
        ),
        (
            "struct Boxed { label: string }
            fn f(b: Boxed) -> usize {
                match b {
                    whole @ Boxed { label } => whole.label.len() + label.len(),
                }
            }",
            "cannot bind `whole` by move while also binding non-Copy subpatterns",
        ),
        (
            "fn f(opt: &mut Option<i32>) -> i32 {
                match opt {
                    whole @ Some(inner) => *inner,
                    None => 0,
                }
            }",
            "cannot bind `whole` as mutable reference alongside inner pattern bindings",
        ),
        (
            "fn f(t: (i32, i32, i32)) -> i32 { match t { (.., ..) => 0 } }",
            "only one `..` rest pattern is allowed",
        ),
        (
            "struct P { x: i32, y: i32 }
            fn f(p: P) -> i32 { match p { P { .., x } => x } }",
            "cannot have fields after `..` in record pattern",
        ),
        (
            "fn f(x: i32) -> i32 { match x { .. => 0 } }",
            "`..` rest pattern is only allowed inside",
        ),
    ] {
        let runtime = match Engine::new().eval_value(source) {
            Err(error) => error,
            Ok(value) => panic!(
                "invalid guard/or/at/rest case succeeded in interpreter with `{value}`: {source}"
            ),
        };
        let compiler = compile(source)
            .err()
            .expect("invalid guard/or/at/rest case compiled in bytecode backend");
        assert!(
            runtime.to_string().contains(expected),
            "{source}: runtime error `{runtime}` did not contain `{expected}`"
        );
        assert!(
            compiler.message.contains(expected),
            "{source}: compile error `{}` did not contain `{expected}`",
            compiler.message
        );
    }
}
