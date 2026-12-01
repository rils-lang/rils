use rils_bytecode::{BytecodeModule, compile};

#[test]
fn declared_hash_contracts_match_interpreter_vm_and_loaded_bytecode() {
    let source = include_str!("fixtures/hash_contracts/valid.rils");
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
fn both_entry_points_reject_invalid_key_operations_during_analysis() {
    let source = include_str!("fixtures/hash_contracts/invalid.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source)
        .err()
        .expect("invalid operation must not compile")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(
            error.contains("required trait `Eq`") && error.contains("insert"),
            "{error}"
        );
    }
}
