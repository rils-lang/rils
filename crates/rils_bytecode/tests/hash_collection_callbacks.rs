use rils_bytecode::{BytecodeModule, compile};

#[test]
fn indexed_collections_use_stored_hashes_and_track_moved_slots() {
    for (name, source) in [
        (
            "collisions and removal",
            include_str!("fixtures/hash_contracts/indexed_operations.rils"),
        ),
        (
            "cloned set keys",
            include_str!("fixtures/hash_contracts/indexed_set_result.rils"),
        ),
    ] {
        let compiled = compile(source).unwrap();
        for (backend, result) in [
            ("interpreter", rils_runtime::eval_value(source).unwrap()),
            ("vm", compiled.execute_value().unwrap()),
            (
                "stripped",
                BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap())
                    .unwrap()
                    .execute_value()
                    .unwrap(),
            ),
        ] {
            assert_eq!(result.get_cloned::<bool>(), Ok(true), "{name} ({backend})");
        }
    }
}

#[test]
fn collections_use_user_hash_and_equality_in_every_backend() {
    let source = include_str!("fixtures/hash_contracts/custom_collections.rils");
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
fn set_algebra_uses_user_hash_and_equality_in_every_backend() {
    let source = include_str!("fixtures/hash_contracts/custom_set_algebra.rils");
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
fn native_function_values_register_their_generic_callback_dependencies() {
    let source = include_str!("fixtures/hash_contracts/callback_function_values.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn hash_callback_errors_propagate_through_every_backend() {
    let source = include_str!("fixtures/hash_contracts/hash_failure.rils");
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

#[test]
fn equality_callback_errors_propagate_through_every_backend() {
    let source = include_str!("fixtures/hash_contracts/equality_failure.rils");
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

#[test]
fn nested_collection_keys_dispatch_user_hash_and_equality() {
    let source = include_str!("fixtures/hash_contracts/nested_collection_key.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn collection_value_clones_dispatch_nested_user_implementations() {
    let source = include_str!("fixtures/hash_contracts/nested_clone_collections.rils");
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
