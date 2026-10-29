use rils_bytecode::{BytecodeModule, compile};

#[test]
fn distinct_trait_instantiations_resolve_in_both_backends() {
    let source = include_str!("fixtures/generic_trait_projections.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (mode, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{mode}");
    }
}
