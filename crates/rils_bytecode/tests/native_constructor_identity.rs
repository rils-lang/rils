use rils_bytecode::{BytecodeModule, compile};

#[test]
fn native_constructors_keep_their_identity_beside_same_named_user_types() {
    for source in [
        include_str!("fixtures/native_constructor_identity/same_module.rils"),
        include_str!("fixtures/native_constructor_identity/signatures.rils"),
        include_str!("fixtures/native_constructor_identity/nested_arguments.rils"),
        include_str!("fixtures/native_constructor_identity/sequence.rils"),
    ] {
        let compiled = compile(source).unwrap_or_else(|error| {
            panic!(
                "compiler: {error} at {}\n{source}",
                &source[error.span.start..error.span.end]
            );
        });
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        let interpreted = rils_runtime::eval_value(source);
        for (backend, value) in [
            (
                "interpreter",
                interpreted.map_err(|error| error.to_string()),
            ),
            (
                "VM",
                compiled.execute_value().map_err(|error| error.to_string()),
            ),
            (
                "loaded VM",
                loaded.execute_value().map_err(|error| error.to_string()),
            ),
        ] {
            let value = value.unwrap_or_else(|error| panic!("{backend}: {error}\n{source}"));
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
        }
    }
}

#[test]
fn imported_native_factory_types_survive_file_compilation() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native_constructor_identity/project/main.rils");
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
fn shadowed_names_do_not_bypass_native_method_requirements() {
    let source = include_str!("fixtures/native_constructor_identity/invalid_key.rils");
    let error = compile(source).err().expect("missing key traits");
    assert!(error.message.contains("required trait"), "{error}");
    let error = rils_runtime::eval_value(source).unwrap_err().to_string();
    assert!(error.contains("required trait"), "{error}");
}
