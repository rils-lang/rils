use rils_bytecode::{BytecodeModule, compile};

#[test]
fn conditional_candidates_preserve_cross_file_trait_aliases() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_bindings/member_project/main.rils");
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
fn conditional_candidates_choose_signature_and_body_in_every_backend() {
    for source in [
        include_str!("fixtures/generic_bindings/conditional_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_enum_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_bound_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_parameterized_members.rils"),
        include_str!("fixtures/generic_bindings/conditional_field_members.rils"),
        include_str!("fixtures/generic_bindings/member_inherent.rils"),
        include_str!("fixtures/generic_bindings/member_qualified.rils"),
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
fn unavailable_and_ambiguous_candidates_are_rejected() {
    for (source, message) in [
        (
            include_str!("fixtures/generic_bindings/member_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/member_unavailable.rils"),
            "does not implement required trait",
        ),
        (
            include_str!("fixtures/generic_bindings/projection_ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/generic_bindings/projection_unavailable.rils"),
            "associated type",
        ),
    ] {
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        let error = compile(source).err().expect(source).to_string();
        assert!(error.contains(message), "{error}");
    }
}
