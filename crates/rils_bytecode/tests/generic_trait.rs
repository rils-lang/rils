use rils_bytecode::compile;
use rils_runtime::eval_value;

#[test]
fn callable_bounds_compile_with_the_same_result_as_the_interpreter() {
    let source = include_str!("fixtures/function_trait_bound.rils");
    let interpreted = eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = rils_bytecode::BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(14));
    }
}

#[test]
fn bytecode_rejects_manual_callable_trait_implementations() {
    let source = include_str!("fixtures/sealed_callable_impl.rils");
    let error = match compile(source) {
        Ok(_) => panic!("a user type must not implement a callable trait"),
        Err(error) => error,
    };
    assert!(error.message.contains("sealed"), "{error}");
}
