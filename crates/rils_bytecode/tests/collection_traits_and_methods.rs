use rils_bytecode::{BytecodeModule, compile};

fn assert_all_backends_true(label: &str, source: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{label} interpreter failed: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("{label} compiler failed: {error}"));
    let bytes = compiled
        .to_bytes()
        .unwrap_or_else(|error| panic!("{label} encode failed: {error}"));
    let loaded = BytecodeModule::from_bytes(&bytes)
        .unwrap_or_else(|error| panic!("{label} decode failed: {error}"));
    for (backend, value) in [
        ("interpreter", interpreted),
        (
            "vm",
            compiled
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} vm failed: {error}")),
        ),
        (
            "loaded vm",
            loaded
                .execute_value()
                .unwrap_or_else(|error| panic!("{label} loaded vm failed: {error}")),
        ),
    ] {
        assert_eq!(
            value.get_cloned::<bool>(),
            Ok(true),
            "{label} ({backend}) returned {value:?}"
        );
    }
}

#[test]
fn collection_traits_and_methods_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "traits_clone_eq_debug",
            include_str!("fixtures/collection_traits_and_methods/traits_clone_eq_debug.rils"),
        ),
        (
            "keys_values_pop_peek",
            include_str!("fixtures/collection_traits_and_methods/keys_values_pop_peek.rils"),
        ),
        (
            "retain_all_collections",
            include_str!("fixtures/collection_traits_and_methods/retain_all_collections.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn collection_retain_error_propagation_agrees_across_backends() {
    let source =
        include_str!("fixtures/collection_traits_and_methods/retain_error_propagation.rils");
    let interp_err = rils_runtime::eval_value(source)
        .expect_err("interpreter must propagate predicate error")
        .to_string();
    let compiled = compile(source).unwrap();
    let bytes = compiled.to_bytes().unwrap();
    let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
    let vm_err = compiled
        .execute_value()
        .expect_err("vm must propagate predicate error")
        .to_string();
    let loaded_err = loaded
        .execute_value()
        .expect_err("loaded vm must propagate predicate error")
        .to_string();
    for (backend, actual) in [
        ("interpreter", interp_err),
        ("vm", vm_err),
        ("loaded vm", loaded_err),
    ] {
        assert!(
            actual.contains("division by zero"),
            "{backend}: expected `division by zero`, got `{actual}`"
        );
    }
}
