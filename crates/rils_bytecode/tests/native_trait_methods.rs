use rils_bytecode::{BytecodeModule, compile};

#[test]
fn structural_equality_methods_use_the_standard_trait() {
    let source = include_str!("fixtures/hash_contracts/native_trait_methods.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}
