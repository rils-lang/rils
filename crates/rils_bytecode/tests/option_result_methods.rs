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
fn option_and_result_helper_methods_agree_across_interpreter_vm_and_reloaded_bytecode() {
    for (label, source) in [
        (
            "expect_str",
            include_str!("fixtures/option_result_methods/expect_str.rils"),
        ),
        (
            "combinators_and_predicates",
            include_str!("fixtures/option_result_methods/combinators_and_predicates.rils"),
        ),
        (
            "as_ref_as_mut_and_borrows",
            include_str!("fixtures/option_result_methods/as_ref_as_mut_and_borrows.rils"),
        ),
        (
            "copied_cloned_default_flatten_transpose",
            include_str!(
                "fixtures/option_result_methods/copied_cloned_default_flatten_transpose.rils"
            ),
        ),
    ] {
        assert_all_backends_true(label, source);
    }
}

#[test]
fn expect_and_expect_err_preserve_str_and_ref_string_error_messages_across_backends() {
    for (label, source, expected) in [
        (
            "option_expect_none",
            include_str!("fixtures/option_result_methods/expect_none_str.rils"),
            "missing via ref",
        ),
        (
            "result_expect_err",
            include_str!("fixtures/option_result_methods/expect_err_str.rils"),
            "failed via ref: cause",
        ),
        (
            "result_expect_err_ok",
            include_str!("fixtures/option_result_methods/expect_err_ok_str.rils"),
            "unexpected ok via ref: 123",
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
