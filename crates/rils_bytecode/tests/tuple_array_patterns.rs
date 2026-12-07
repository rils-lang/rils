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
fn tuple_and_array_patterns_match_across_interpreter_and_vm() {
    assert_backends(include_str!("fixtures/tuple_array_patterns.rils"));
}

#[test]
fn tuple_and_array_patterns_check_exhaustiveness_and_reachability() {
    let missing_tuple = analyze(
        "fn f(p: (bool, bool)) -> i32 {
            match p {
                (true, _) => 1,
                (_, false) => 2,
            }
        }",
    )
    .unwrap();
    assert!(
        missing_tuple.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Error
                && d.message.contains("non-exhaustive match")
                && d.message.contains("(false, true)")
        }),
        "{:?}",
        missing_tuple.diagnostics
    );

    let missing_array = analyze(
        "fn f(a: [bool; 2]) -> i32 {
            match a {
                [true, _] => 1,
                [_, false] => 2,
            }
        }",
    )
    .unwrap();
    assert!(
        missing_array.diagnostics.iter().any(|d| {
            d.severity == DiagnosticSeverity::Error
                && d.message.contains("non-exhaustive match")
                && d.message.contains("[false, true]")
        }),
        "{:?}",
        missing_array.diagnostics
    );

    let unreachable = analyze(
        "fn f(a: [bool; 2], e: [i32; 0]) -> i32 {
            let x = match a {
                [true, _] => 1,
                [false, true] => 2,
                [false, false] => 3,
                _ => 4,
            };
            let y = match e {
                [] => 1,
                _ => 2,
            };
            x + y
        }",
    )
    .unwrap();
    let warnings: Vec<_> = unreachable
        .diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Warning && d.message.contains("unreachable"))
        .collect();
    assert_eq!(warnings.len(), 2, "{:?}", unreachable.diagnostics);
}

#[test]
fn tuple_and_array_pattern_errors_are_rejected_in_both_backends() {
    for (source, expected) in [
        (
            "fn f(p: (i32, i32, i32)) -> i32 { match p { (a, b) => a + b, _ => 0 } }",
            "tuple pattern has 2 elements, expected 3",
        ),
        (
            "fn f(a: [i32; 3]) -> i32 { match a { [x, y] => x + y, _ => 0 } }",
            "array pattern has 2 elements, expected 3",
        ),
        (
            "fn f(s: &[i32]) -> i32 { match s { [x, y] => *x + *y, _ => 0 } }",
            "array pattern requires a fixed-size array",
        ),
        (
            "fn f(v: i32) -> i32 { match v { (x, y) => x + y, _ => 0 } }",
            "tuple pattern cannot match value of type `i32`",
        ),
        (
            "fn f(v: i32) -> i32 { match v { [x] => x, _ => 0 } }",
            "array pattern cannot match value of type `i32`",
        ),
        (
            "fn f(p: (u8, i32)) -> i32 { match p { (300, x) => x, _ => 0 } }",
            "outside the `u8` range",
        ),
        (
            "fn f(a: [u8; 2]) -> u8 { match a { [1i32, x] => x, _ => 0 } }",
            "expected `u8`",
        ),
        (
            "fn bad(seed: &i32) -> &i32 { let p = (1i32, 2i32); let _ = seed; match &p { (a, _) => a } }",
            "cannot be returned",
        ),
        (
            "fn bad(seed: &i32) -> &i32 { let a = [1i32, 2i32]; let _ = seed; match &a { [x, _] => x } }",
            "cannot be returned",
        ),
        (
            "fn bad() { let mut n = 1i32; let p: (i32, &mut i32) = (0, &mut n); match &p { (_, r) => { **r = 2; } } }",
            "shared reference blocks mutable reference",
        ),
    ] {
        let runtime = Engine::new()
            .eval_value(source)
            .expect_err("invalid pattern succeeded in interpreter");
        let compiler = compile(source)
            .err()
            .expect("invalid pattern compiled in bytecode backend");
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
