use rils::{BytecodeModule, Value, compile, eval_value};

fn assert_backends(source: &str) {
    let expected = Value::from(rils::value::native_bool(true));
    assert_eq!(eval_value(source).unwrap(), expected);
    let module = compile(source).unwrap();
    assert_eq!(module.execute_value().unwrap(), expected);
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.execute_value().unwrap(), expected);
}

#[test]
fn nested_reference_methods() {
    assert_backends(include_str!("fixtures/borrowed_native_members.rils"));
}

#[test]
fn inferred_range_clone() {
    assert_backends(include_str!("fixtures/inferred_range_clone.rils"));
}

#[test]
fn inferred_shared_handles() {
    assert_backends(include_str!("fixtures/inferred_shared_handles.rils"));
}

#[test]
fn numeric_result_joins_preserve_outer_types_across_backends() {
    assert_backends(include_str!("fixtures/numeric_result_joins.rils"));
}

#[test]
fn incomplete_types_and_conflicting_joins_fail_before_execution() {
    for (source, expected) in [
        (
            "struct A {} fn bad(x: A) { let y = x.missing; } 42",
            "cannot infer",
        ),
        (
            "struct A {} fn bad(x: A) { let y = (42, x.missing); } 42",
            "cannot infer",
        ),
        (
            "struct A {} fn bad(x: A) { let y = match true { true => 0, false => x.missing }; } 42",
            "cannot infer",
        ),
        (
            "fn bad(x: bool) { if x { return 1; } return false; } 42",
            "return type",
        ),
        ("fn bad() { let a = [1, false, 2]; } 42", "array element"),
        (
            "fn bad() { let a: [i32; 3] = [1, false, 2]; } 42",
            "array element",
        ),
        (
            "struct A {} fn bad(x: A) { let y: i32 = x.missing; } 42",
            "cannot infer",
        ),
        ("fn recursive() { recursive() } 42", "return type"),
        ("fn unused(value) { 42 } 42", "cannot infer"),
        (
            "fn bad(x: i32) { let a = match x { 0 => 1, 1 => false, _ => 2 }; } 42",
            "match arm",
        ),
        (
            "mod a { pub enum E { Unit } } mod b { pub enum E { Unit } } fn bad() { let x = a::E::Unit; match x { b::E::Unit => 1, _ => 0 } } 42",
            "does not belong",
        ),
    ] {
        for error in [
            eval_value(source)
                .err()
                .unwrap_or_else(|| panic!("invalid program evaluated: {source}"))
                .to_string(),
            compile(source)
                .err()
                .expect("invalid program compiled")
                .to_string(),
        ] {
            assert!(error.contains(expected), "{source}: {error}");
        }
    }
}
