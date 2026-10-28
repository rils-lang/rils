use rils_bytecode::{BytecodeModule, compile};

#[test]
fn function_values_do_not_capture_the_scope_where_they_are_stored() {
    for source in [
        include_str!("fixtures/function_value_references/native.rils"),
        include_str!("fixtures/function_value_references/user.rils"),
        include_str!("fixtures/function_value_references/parameter.rils"),
        include_str!("fixtures/function_value_references/returned.rils"),
        include_str!("fixtures/function_value_references/branches.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter: {error}\n{source}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler: {error}\n{source}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (backend, result) in [
            ("interpreter", Ok(interpreted)),
            ("VM", compiled.execute_value()),
            ("loaded VM", loaded.execute_value()),
        ] {
            let result = result.unwrap_or_else(|error| panic!("{backend}: {error}\n{source}"));
            assert_eq!(result.get_cloned::<bool>(), Ok(true), "{backend}\n{source}");
        }
    }
}

#[test]
fn local_function_environments_and_reference_results_cannot_escape_reference_rules() {
    for (source, expected) in [
        (
            include_str!("fixtures/function_value_references/capture_before.rils"),
            "capture local references",
        ),
        (
            include_str!("fixtures/function_value_references/capture_after.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_moved.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_parent.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_branch.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_match.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_while.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_loop.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/capture_for.rils"),
            "scope captured by a local function",
        ),
        (
            include_str!("fixtures/function_value_references/escape.rils"),
            "reference",
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
        let compiled = compile(source).err().expect("invalid reference usage");
        for error in [interpreted, compiled.message] {
            assert!(error.contains(expected), "{error}\n{source}");
        }
    }
}
