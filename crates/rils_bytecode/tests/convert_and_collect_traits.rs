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
fn convert_and_collect_traits_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "numeric_from_and_try_from",
            include_str!("fixtures/convert_and_collect/numeric_from_and_try_from.rils"),
        ),
        (
            "collections_and_strings",
            include_str!("fixtures/convert_and_collect/collections_and_strings.rils"),
        ),
        (
            "collect_and_adapters",
            include_str!("fixtures/convert_and_collect/collect_and_adapters.rils"),
        ),
        (
            "user_impls_and_constrained_structs",
            include_str!("fixtures/convert_and_collect/user_impls_and_constrained_structs.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}
