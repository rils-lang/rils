use rils_bytecode::{BytecodeModule, compile};

#[test]
fn inherited_members_keep_cross_file_reexport_identity() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/inherited_members/project/main.rils");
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
fn inherited_members_and_nested_projections_agree_in_every_backend() {
    for (name, source) in [
        (
            "borrowed",
            include_str!("fixtures/inherited_members/borrowed.rils"),
        ),
        (
            "diamond",
            include_str!("fixtures/inherited_members/diamond.rils"),
        ),
        (
            "nested",
            include_str!("fixtures/inherited_members/nested_projection.rils"),
        ),
    ] {
        let interpreted =
            rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let module = compile(source).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
        }
    }
}

#[test]
fn inherited_ambiguity_is_rejected_in_unused_functions() {
    for source in [
        include_str!("fixtures/inherited_members/ambiguous.rils"),
        include_str!("fixtures/inherited_members/ambiguous_factory.rils"),
        include_str!("fixtures/inherited_members/nested_ambiguous.rils"),
    ] {
        let error = rils_runtime::eval_value(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"))
            .to_string();
        assert!(error.contains("ambiguous"), "{error}");
        let error = compile(source).err().expect(source).to_string();
        assert!(error.contains("ambiguous"), "{error}");
    }
}
