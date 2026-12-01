use rils_bytecode::{BytecodeModule, compile};

#[test]
fn cloned_map_iterators_dispatch_nested_user_clone_in_every_backend() {
    let source = include_str!("fixtures/hash_contracts/map_clone_iterators.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}

#[test]
fn cloned_map_iterators_propagate_callback_failure() {
    let source = include_str!("fixtures/hash_contracts/map_clone_iterator_failure.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        interpreted,
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("bounds") || error.contains("index"),
            "{error}"
        );
    }
}
