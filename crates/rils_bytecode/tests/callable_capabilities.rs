use rils_bytecode::{BytecodeModule, compile};

#[test]
fn callable_capabilities_agree_across_execution_backends() {
    for (case, source) in [
        (
            "native",
            include_str!("fixtures/callable_capabilities/native.rils"),
        ),
        (
            "captures",
            include_str!("fixtures/callable_capabilities/captures.rils"),
        ),
        (
            "forwarding",
            include_str!("fixtures/callable_capabilities/forwarding.rils"),
        ),
        (
            "methods",
            include_str!("fixtures/callable_capabilities/methods.rils"),
        ),
        (
            "projections",
            include_str!("fixtures/callable_capabilities/projections.rils"),
        ),
        (
            "iterators",
            include_str!("fixtures/callable_capabilities/iterators.rils"),
        ),
    ] {
        let analysis = rils_frontend::analysis::analyze(source).unwrap();
        assert!(
            analysis.first_error().is_none(),
            "{case}: {:?}\n{:?}",
            analysis.diagnostics,
            analysis.typeck_results.callable_capabilities
        );
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("{case} interpreter: {error}"));
        let compiled = compile(source).unwrap_or_else(|error| panic!("{case} compiler: {error}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{case}");
        }
    }
}

#[test]
fn callable_capabilities_keep_source_identity_across_modules() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/callable_capabilities/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let compiled = rils_bytecode::compile_file(&entry).unwrap();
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
fn callable_capabilities_reject_invalid_contracts_before_execution() {
    for source in [
        include_str!("fixtures/callable_capabilities/native_wrong_arity.rils"),
        include_str!("fixtures/callable_capabilities/native_wrong_kind.rils"),
        include_str!("fixtures/callable_capabilities/native_unknown_kind.rils"),
        include_str!("fixtures/callable_capabilities/wrong_kind.rils"),
        include_str!("fixtures/callable_capabilities/wrong_signature.rils"),
        include_str!("fixtures/callable_capabilities/repeated_once.rils"),
        include_str!("fixtures/callable_capabilities/loop_once.rils"),
        include_str!("fixtures/callable_capabilities/branch_once.rils"),
        include_str!("fixtures/callable_capabilities/repeated_field.rils"),
        include_str!("fixtures/callable_capabilities/wrong_projection_kind.rils"),
        include_str!("fixtures/callable_capabilities/iterator_once.rils"),
    ] {
        let analysis = rils_frontend::analysis::analyze(source).unwrap();
        assert!(analysis.first_error().is_some(), "{source}");
        assert!(rils_runtime::eval_value(source).is_err(), "{source}");
        assert!(compile(source).is_err(), "{source}");
    }
}

#[test]
fn native_callback_capabilities_survive_erased_function_aliases() {
    let source = include_str!("fixtures/callable_capabilities/native_alias_wrong_kind.rils");
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        rils_runtime::eval_value(source).unwrap_err().to_string(),
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(error.contains("capture capability"), "{error}");
        assert!(!error.contains("callback must not run"), "{error}");
    }
}

#[test]
fn native_callback_capabilities_report_the_declared_requirement() {
    for source in [
        include_str!("fixtures/callable_capabilities/native_wrong_kind.rils"),
        include_str!("fixtures/callable_capabilities/native_unknown_kind.rils"),
    ] {
        let analysis = rils_frontend::analysis::analyze(source).unwrap();
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|error| error.message.contains("capture capability")
                    && error.message.contains("core::ops::FnMut")),
            "{:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn callable_capabilities_enforce_consumption_when_the_static_signature_is_erased() {
    let source = include_str!("fixtures/callable_capabilities/erased_once.rils");
    assert!(
        rils_frontend::analysis::analyze(source)
            .unwrap()
            .first_error()
            .is_none()
    );
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        rils_runtime::eval_value(source).unwrap_err().to_string(),
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("moved") || error.contains("consumed"),
            "{error}"
        );
    }
}

#[test]
fn callable_capabilities_survive_explicit_specialization_and_function_aliases() {
    let source = include_str!("fixtures/callable_capabilities/specialized_wrong_kind.rils");
    assert!(
        rils_frontend::analysis::analyze(source)
            .unwrap()
            .first_error()
            .is_none()
    );
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        rils_runtime::eval_value(source).unwrap_err().to_string(),
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(error.contains("capture capability"), "{error}");
    }
}
