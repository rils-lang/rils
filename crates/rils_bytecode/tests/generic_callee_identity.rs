use rils_bytecode::{BytecodeModule, compile, compile_file};

#[test]
fn resolved_generic_callees_agree_in_every_backend() {
    for source in [
        include_str!("fixtures/generic_callee_identity/local.rils"),
        include_str!("fixtures/generic_callee_identity/imports.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
        }
    }
}

#[test]
fn generic_shadowing_checks_the_local_declarations_requirements() {
    for (source, expected) in [
        (
            include_str!("fixtures/generic_callee_identity/arity.rils"),
            "expects 1 type arguments",
        ),
        (
            include_str!("fixtures/generic_callee_identity/bound.rils"),
            "Copy",
        ),
    ] {
        let compiled = compile(source).err().expect("invalid local generic call");
        let interpreted = rils_runtime::eval_value(source).unwrap_err();
        assert!(compiled.message.contains(expected), "{compiled}");
        let runtime_expected = if expected == "expects 1 type arguments" {
            "expects 1 arguments"
        } else {
            expected
        };
        assert!(
            interpreted.to_string().contains(runtime_expected),
            "{interpreted}"
        );
    }
}

#[test]
fn resolved_generic_callees_keep_cross_file_types_and_import_aliases() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_callee_identity/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = compile_file(entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}
