use rils_bytecode::{BytecodeModule, compile};

#[test]
fn alias_associated_calls_match_all_backends() {
    for source in [
        include_str!("fixtures/alias_associated_calls/constructors.rils"),
        include_str!("fixtures/alias_associated_calls/methods.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
        }
    }
}
