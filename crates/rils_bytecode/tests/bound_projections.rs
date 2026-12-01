use rils_bytecode::{BytecodeModule, compile};

#[test]
fn generic_projections_keep_the_declared_trait_in_every_backend() {
    for source in [
        include_str!("fixtures/generic_bindings/bound_projection.rils"),
        include_str!("fixtures/generic_bindings/bound_projection_method.rils"),
        include_str!("fixtures/generic_bindings/bound_projection_parameterized.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let module = compile(source).unwrap();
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

#[test]
fn generic_projections_preserve_cross_file_bound_aliases() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_bindings/bound_projection_project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn invalid_generic_projections_are_rejected_even_in_unused_declarations() {
    for (source, message) in [
        (
            include_str!("fixtures/generic_bindings/bound_projection_recursive_alias.rils"),
            "declared trait bounds",
        ),
        (
            include_str!("fixtures/generic_bindings/bound_projection_trait_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/bound_projection_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/bound_projection_missing.rils"),
            "declared trait bounds",
        ),
        (
            include_str!("fixtures/generic_bindings/bound_projection_local.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/bound_projection_method_ambiguous.rils"),
            "ambiguous",
        ),
    ] {
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        let error = compile(source).err().expect(source).to_string();
        assert!(error.contains(message), "{error}");
    }
}
