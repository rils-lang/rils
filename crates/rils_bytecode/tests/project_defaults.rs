use rils_bytecode::BytecodeModule;

#[test]
fn project_defaults_keep_their_lexical_module_in_every_backend() {
    for path in ["main.rils", "configured/src/main.rils"] {
        let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/project_defaults")
            .join(path);
        let interpreted = rils_runtime::Engine::new()
            .eval_file_value(&entry)
            .unwrap_or_else(|error| panic!("{path}: {error:?}"));
        let module =
            rils_bytecode::compile_file(&entry).unwrap_or_else(|error| panic!("{path}: {error:?}"));
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}
