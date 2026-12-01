use rils_bytecode::{BytecodeModule, compile};

#[test]
fn declared_bounds_allow_copy_values_and_leave_other_methods_unconstrained() {
    let source = include_str!("fixtures/method_requirements/valid.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn deque_cloned_methods_require_clone_even_when_empty() {
    let source = include_str!("fixtures/method_requirements/deque_non_clone.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source)
        .err()
        .expect("invalid source must not compile")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(error.contains("required trait `Clone`"), "{error}");
    }
}

#[test]
fn both_entry_points_reject_unsatisfied_method_bounds_before_execution() {
    for source in [
        include_str!("fixtures/method_requirements/non_copy.rils"),
        include_str!("fixtures/method_requirements/missing_bound.rils"),
        include_str!("fixtures/method_requirements/qualified.rils"),
        include_str!("fixtures/method_requirements/explicit.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
        let compiled = compile(source)
            .err()
            .expect("invalid source must not compile")
            .to_string();
        for error in [interpreted, compiled] {
            assert!(error.contains("required trait `Copy`"), "{source}\n{error}");
        }
    }
}
