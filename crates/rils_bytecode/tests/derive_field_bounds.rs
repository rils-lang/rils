use rils_bytecode::{BytecodeModule, compile};

#[test]
fn resolved_field_constraints_support_nested_derived_native_keys() {
    for source in [
        include_str!("fixtures/derive_field_bounds/valid.rils"),
        include_str!("fixtures/derive_field_bounds/trait_shadow.rils"),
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
    let entry = fixtures.join("project/main.rils");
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
    let invalid = fixtures.join("project_invalid/main.rils");
    let error = rils_bytecode::compile_file(&invalid)
        .err()
        .expect("invalid dependency rejected");
    assert!(error.to_string().contains("cannot derive"), "{error}");
    let error = rils_runtime::Engine::new()
        .eval_file_value(&invalid)
        .unwrap_err();
    assert!(error.to_string().contains("cannot derive"), "{error}");
}

#[test]
fn every_resolved_field_must_implement_the_registered_trait() {
    for source in [
        include_str!("fixtures/derive_field_bounds/parent_shadow.rils"),
        include_str!("fixtures/derive_field_bounds/native_float.rils"),
        include_str!("fixtures/derive_field_bounds/nested_invalid.rils"),
        include_str!("fixtures/derive_field_bounds/wrong_trait.rils"),
    ] {
        let error = compile(source).err().expect("invalid field rejected");
        assert!(error.message.contains("cannot derive"), "{error}");
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains("cannot derive"), "{error}");
    }
}
