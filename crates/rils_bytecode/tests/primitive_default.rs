use rils_bytecode::{BytecodeModule, compile};

#[test]
fn mapped_primitive_defaults_agree_across_backends() {
    for (name, source) in [
        (
            "paths",
            include_str!("fixtures/primitive_default/paths.rils"),
        ),
        (
            "nested",
            include_str!("fixtures/primitive_default/nested.rils"),
        ),
        (
            "aliases",
            include_str!("fixtures/primitive_default/aliases.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("{name}, interpreter: {error}"));
        let module = compile(source).unwrap_or_else(|error| panic!("{name}, compile: {error}"));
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
