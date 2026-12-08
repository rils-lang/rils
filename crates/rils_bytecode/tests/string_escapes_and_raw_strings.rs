use rils_bytecode::{BytecodeModule, compile};

#[test]
fn string_escapes_and_raw_strings_match_across_interpreter_vm_and_reloaded_bytecode() {
    let source = include_str!("fixtures/string_escapes_and_raw_strings.rils");
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("interpreter rejected fixture: {error}"));
    let compiled =
        compile(source).unwrap_or_else(|error| panic!("compiler rejected fixture: {error}"));
    let bytes = compiled.to_bytes().expect("bytecode must serialize");
    let loaded = BytecodeModule::from_bytes(&bytes).expect("serialized bytecode must reload");

    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().expect("vm must execute")),
        (
            "reloaded vm",
            loaded.execute_value().expect("reloaded vm must execute"),
        ),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}
