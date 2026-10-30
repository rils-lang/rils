use rils_bytecode::{BytecodeModule, compile};

#[test]
fn vec_and_array_search_dispatch_partial_eq_and_short_circuit() {
    for source in [
        include_str!("fixtures/sequence_search/custom_equality.rils"),
        include_str!("fixtures/sequence_search/shadowed_trait.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (backend, value) in [
            ("interpreter", interpreted),
            ("vm", compiled.execute_value().unwrap()),
            ("loaded vm", loaded.execute_value().unwrap()),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
        }
    }
}

#[test]
fn search_propagates_comparison_errors() {
    for source in [
        include_str!("fixtures/sequence_search/error_vec.rils"),
        include_str!("fixtures/sequence_search/error_array.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for error in [
            interpreted,
            compiled.execute_value().unwrap_err().to_string(),
            loaded.execute_value().unwrap_err().to_string(),
        ] {
            assert!(error.contains("zero"), "{error}");
        }
    }
}

#[test]
fn search_requires_element_equality() {
    for source in [
        include_str!("fixtures/sequence_search/missing_vec.rils"),
        include_str!("fixtures/sequence_search/missing_array.rils"),
        include_str!("fixtures/sequence_search/missing_generic.rils"),
    ] {
        let error = compile(source)
            .err()
            .expect("missing equality must be rejected");
        assert!(error.to_string().contains("PartialEq"), "{error}");
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains("PartialEq"), "{error}");
    }
}
