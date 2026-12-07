use rils_bytecode::{BytecodeModule, compile};

#[test]
fn resolved_field_constraints_support_nested_derived_native_keys() {
    for source in [
        include_str!("fixtures/derive_field_bounds/valid.rils"),
        include_str!("fixtures/derive_field_bounds/trait_shadow.rils"),
        include_str!("fixtures/derive_field_bounds/debug_valid.rils"),
    ] {
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::eval_value(source).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn derived_constraints_keep_source_identity_across_files() {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/derive_field_bounds");
    for (valid, invalid) in [
        ("project/main.rils", "project_invalid/main.rils"),
        ("project_debug/main.rils", "project_debug_invalid/main.rils"),
    ] {
        let entry = fixtures.join(valid);
        let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
        let compiled = rils_bytecode::compile_file(&entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{valid}");
        }
        let invalid_path = fixtures.join(invalid);
        let error = rils_bytecode::compile_file(&invalid_path)
            .err()
            .expect("invalid dependency rejected");
        assert!(
            error.to_string().contains("cannot derive"),
            "{invalid}: {error}"
        );
        let error = rils_runtime::Engine::new()
            .eval_file_value(&invalid_path)
            .unwrap_err();
        assert!(
            error.to_string().contains("cannot derive"),
            "{invalid}: {error}"
        );
    }
}

#[test]
fn every_resolved_field_must_implement_the_registered_trait() {
    for source in [
        include_str!("fixtures/derive_field_bounds/parent_shadow.rils"),
        include_str!("fixtures/derive_field_bounds/native_float.rils"),
        include_str!("fixtures/derive_field_bounds/nested_invalid.rils"),
        include_str!("fixtures/derive_field_bounds/wrong_trait.rils"),
        include_str!("fixtures/derive_field_bounds/debug_cross_module_invalid.rils"),
        include_str!("fixtures/derive_field_bounds/debug_shadowed_trait_invalid.rils"),
        include_str!("fixtures/derive_field_bounds/debug_generic_invalid.rils"),
    ] {
        let error = compile(source).err().expect("invalid field rejected");
        assert!(error.message.contains("cannot derive"), "{error}");
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains("cannot derive"), "{error}");
    }
}
