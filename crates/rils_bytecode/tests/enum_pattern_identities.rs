use rils_bytecode::{BytecodeModule, compile};

#[test]
fn enum_pattern_identities_match_in_both_backends_and_after_loading() {
    for (name, source) in [
        (
            "structured",
            include_str!("fixtures/enum_pattern_identities/structured.rils"),
        ),
        (
            "unit",
            include_str!("fixtures/enum_pattern_identities/unit.rils"),
        ),
        (
            "native",
            include_str!("fixtures/enum_pattern_identities/native.rils"),
        ),
        (
            "shadow",
            include_str!("fixtures/enum_pattern_identities/shadow.rils"),
        ),
        (
            "ownership",
            include_str!("fixtures/enum_pattern_identities/ownership.rils"),
        ),
    ] {
        let compiled = compile(source).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{name}: {error:?}")),
            compiled
                .execute_value()
                .unwrap_or_else(|error| panic!("{name}: {error:?}")),
            loaded
                .execute_value()
                .unwrap_or_else(|error| panic!("{name}: {error:?}")),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
        }
    }
}

#[test]
fn enum_pattern_identities_cross_file_reexports() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/enum_pattern_identities/project/main.rils");
    let compiled = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::Engine::new().eval_file_value(&entry).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}
