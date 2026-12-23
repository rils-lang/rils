use rils::{BytecodeModule, Value, compile, eval_value};

fn assert_native_string(value: Value, expected: &str) {
    assert_eq!(value.get_cloned::<String>().ok().as_deref(), Some(expected));
    let Value::Native(object) = value else {
        panic!("string result must retain native storage");
    };
    assert_eq!(object.descriptor().rils_type().to_string(), "string");
}

#[test]
fn native_string_matches_in_interpreter_vm_and_loaded_bytecode() {
    for (source, expected) in [
        ("\"héllo\".to_string()", "héllo"),
        ("\"a\".to_string() + \"b\"", "ab"),
        (include_str!("fixtures/native_string.rils"), "HÉLLO!"),
    ] {
        assert_native_string(eval_value(source).unwrap(), expected);
        let compiled = compile(source).unwrap();
        assert_native_string(compiled.execute_value().unwrap(), expected);
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        assert_native_string(loaded.execute_value().unwrap(), expected);
    }
}
