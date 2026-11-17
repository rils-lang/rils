use rils_bytecode::{BytecodeModule, compile};

#[test]
fn strict_impl_matching_preserves_inference_and_dispatch_across_backends() {
    let source = include_str!("fixtures/strict_impl_matching/valid.rils");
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

#[test]
fn nested_parameters_do_not_inherit_a_concrete_impl() {
    let source = include_str!("fixtures/strict_impl_matching/invalid.rils");
    assert!(rils_runtime::eval_value(source).is_err());
    assert!(compile(source).is_err());
}
