use rils_bytecode::{BytecodeModule, compile};

#[test]
fn imported_alias_cannot_capture_a_borrowed_method_receiver() {
    let source = include_str!("fixtures/callable_owner_identity/borrowed_alias.rils");
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("bound method values cannot capture a local reference")),
        "{:?}",
        analysis.diagnostics
    );
    let error = compile(source)
        .err()
        .expect("borrowed bound method must be rejected");
    assert!(error.message.contains("bound method values"), "{error:?}");
}

#[test]
fn method_calls_and_values_keep_their_resolved_owner() {
    for source in [
        include_str!("fixtures/callable_owner_identity/nested_native.rils"),
        include_str!("fixtures/callable_owner_identity/namespaces.rils"),
        include_str!("fixtures/callable_owner_identity/traits.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter: {error}\n{source}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler: {error}\n{source}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (backend, value) in [
            ("interpreter", Ok(interpreted)),
            ("VM", compiled.execute_value()),
            ("loaded VM", loaded.execute_value()),
        ] {
            let value = value.unwrap_or_else(|error| panic!("{backend}: {error}\n{source}"));
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}\n{source}");
        }
    }
}

#[test]
fn imported_method_values_keep_owner_identity_in_file_compilation() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/callable_owner_identity/project/main.rils");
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
