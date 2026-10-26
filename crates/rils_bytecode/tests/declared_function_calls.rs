use rils_bytecode::{BytecodeModule, compile};

#[test]
fn shadowing_functions_and_import_aliases_call_their_declarations_in_every_backend() {
    let source = include_str!("fixtures/declared_function_calls.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        (
            "interpreter",
            rils_runtime::eval_value(source).map_err(|error| error.to_string()),
        ),
        (
            "VM",
            module.execute_value().map_err(|error| error.to_string()),
        ),
        (
            "loaded VM",
            loaded.execute_value().map_err(|error| error.to_string()),
        ),
    ] {
        let value = value.unwrap_or_else(|error| panic!("{backend}: {error}"));
        assert_eq!(value.get_cloned::<i32>(), Ok(42), "{backend}");
    }
}
