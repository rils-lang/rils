use rils_bytecode::BytecodeModule;

#[test]
fn inline_defaults_keep_their_definition_environment_in_every_backend() {
    let mut failures = Vec::new();
    for (name, source) in [
        (
            "local",
            include_str!("fixtures/project_defaults/inline/local.rils"),
        ),
        (
            "nested",
            include_str!("fixtures/project_defaults/inline/nested.rils"),
        ),
        (
            "reexport",
            include_str!("fixtures/project_defaults/inline/reexport.rils"),
        ),
        (
            "generic",
            include_str!("fixtures/project_defaults/inline/generic.rils"),
        ),
        (
            "root",
            include_str!("fixtures/project_defaults/inline/root.rils"),
        ),
    ] {
        let mut check = |backend: &str, result: Result<rils_runtime::Value, String>| match result {
            Ok(value) if value.get_cloned::<bool>() == Ok(true) => {}
            Ok(value) => failures.push(format!("{name}, {backend}: expected true, got {value:?}")),
            Err(error) => failures.push(format!("{name}, {backend}: {error}")),
        };
        check(
            "interpreter",
            rils_runtime::eval_value(source).map_err(|error| error.to_string()),
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/project_defaults/inline")
            .join(format!("{name}.rils"));
        check(
            "file interpreter",
            rils_runtime::Engine::new()
                .eval_file_value(path)
                .map_err(|error| error.to_string()),
        );
        match rils_bytecode::compile(source) {
            Ok(module) => {
                check(
                    "VM",
                    module.execute_value().map_err(|error| error.to_string()),
                );
                check(
                    "loaded VM",
                    module
                        .to_bytes()
                        .and_then(|bytes| BytecodeModule::from_bytes(&bytes))
                        .map_err(|error| error.to_string())
                        .and_then(|module| {
                            module.execute_value().map_err(|error| error.to_string())
                        }),
                );
            }
            Err(error) => check("compile", Err(error.to_string())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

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
