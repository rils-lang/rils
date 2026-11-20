use rils::Value;
#[test]
fn reexport_boundaries_agree_in_interpreter_and_bytecode() {
    for name in ["main.rils", "generic.rils", "glob.rils"] {
        let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/reexport_boundaries")
            .join(name);
        let interpreted = rils::Engine::new().eval_file_value(&entry).unwrap();
        let compiled = rils::compile_file(&entry).unwrap().execute_value().unwrap();
        assert_eq!(
            interpreted,
            Value::from(rils::value::native_i32(42)),
            "{name}"
        );
        assert_eq!(compiled, interpreted, "{name}");
    }
}

#[test]
fn reexport_boundaries_reject_private_type_and_variant_leaks() {
    for name in [
        "private_type.rils",
        "private_variant.rils",
        "moved_value.rils",
    ] {
        let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/reexport_boundaries")
            .join(name);
        let interpreted = rils::Engine::new().eval_file_value(&entry);
        let compiled = rils::compile_file(&entry);
        assert!(interpreted.is_err(), "{name}: {interpreted:?}");
        assert!(compiled.is_err(), "{name} compiled a private export");
    }
}
#[test]
fn reexport_chains_agree_in_interpreter_and_bytecode() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/reexports/src/main.rils");
    let interpreted = rils::Engine::new().eval_file_value(&entry).unwrap();
    let compiled = rils::compile_file(&entry).unwrap().execute_value().unwrap();
    assert_eq!(interpreted, Value::from(rils::value::native_i32(42)));
    assert_eq!(compiled, interpreted);
}
