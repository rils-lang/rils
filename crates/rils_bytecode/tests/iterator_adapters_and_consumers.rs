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
fn iterator_adapters_and_consumers_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "lazy_adapters",
            include_str!("fixtures/iterator_adapters_and_consumers/lazy_adapters.rils"),
        ),
        (
            "consumers_and_sum",
            include_str!("fixtures/iterator_adapters_and_consumers/consumers_and_sum.rils"),
        ),
        (
            "mut_self_resumable",
            include_str!("fixtures/iterator_adapters_and_consumers/mut_self_resumable.rils"),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn iterator_adapter_and_sum_error_propagation_agrees_across_backends() {
    let cases = [
        (
            "take_while division by zero",
            include_str!("fixtures/iterator_adapters_and_consumers/error_propagation.rils"),
            "division by zero",
        ),
        (
            "sum integer overflow",
            "let _: i8 = [100i8, 100i8].into_iter().sum(); true",
            "overflow",
        ),
    ];
    for (label, source, expected) in cases {
        let interp_err = rils_runtime::eval_value(source)
            .expect_err(&format!("{label}: interpreter must fail"))
            .to_string();
        let compiled = compile(source).unwrap();
        let bytes = compiled.to_bytes().unwrap();
        let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
        let vm_err = compiled
            .execute_value()
            .expect_err(&format!("{label}: vm must fail"))
            .to_string();
        let loaded_err = loaded
            .execute_value()
            .expect_err(&format!("{label}: loaded vm must fail"))
            .to_string();
        for (backend, actual) in [
            ("interpreter", interp_err),
            ("vm", vm_err),
            ("loaded vm", loaded_err),
        ] {
            assert!(
                actual.to_lowercase().contains(expected),
                "[{label}] {backend}: expected `{expected}`, got `{actual}`"
            );
        }
    }
}
