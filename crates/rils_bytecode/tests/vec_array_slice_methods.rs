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
fn vec_array_and_slice_methods_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "traits_and_capacity",
            include_str!("fixtures/vec_array_slice_methods/traits_and_capacity.rils"),
        ),
        (
            "views_and_borrows",
            include_str!("fixtures/vec_array_slice_methods/views_and_borrows.rils"),
        ),
        (
            "algorithms_and_join",
            include_str!("fixtures/vec_array_slice_methods/algorithms_and_join.rils"),
        ),
        (
            "array_slice_to_vec_and_iter",
            include_str!("fixtures/vec_array_slice_methods/array_slice_to_vec_and_iter.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn vec_swap_and_reserve_error_paths_agree_across_backends() {
    for (label, source, expected) in [
        (
            "swap_oob",
            include_str!("fixtures/vec_array_slice_methods/swap_oob.rils"),
            "out of bounds",
        ),
        (
            "reserve_overflow",
            include_str!("fixtures/vec_array_slice_methods/reserve_overflow.rils"),
            "overflow",
        ),
    ] {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err("{label} interpreter must fail")
            .to_string();
        let compiled = compile(source).unwrap();
        let bytes = compiled.to_bytes().unwrap();
        let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
        let vm_err = compiled
            .execute_value()
            .expect_err("{label} vm must fail")
            .to_string();
        let loaded_err = loaded
            .execute_value()
            .expect_err("{label} loaded vm must fail")
            .to_string();
        for (backend, actual) in [
            ("interpreter", interp_err),
            ("vm", vm_err),
            ("loaded vm", loaded_err),
        ] {
            assert!(
                actual.contains(expected),
                "{label} ({backend}): expected `{expected}`, got `{actual}`"
            );
        }
    }
}
