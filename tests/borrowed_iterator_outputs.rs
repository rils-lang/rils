use rils::{BytecodeModule, Value, compile, eval_value};

#[test]
fn native_borrowed_outputs_match_interpreter_vm_and_loaded_bytecode() {
    assert_all_backends(include_str!("fixtures/borrowed_iterator_outputs.rils"));
}

#[test]
fn borrowed_cursor_tuples_keep_distinct_source_provenance() {
    assert_all_backends(include_str!(
        "fixtures/declared_cursor/borrowed_tuples.rils"
    ));
}

#[test]
fn borrowed_cursor_tuple_references_cannot_escape_local_sources() {
    let source = include_str!("fixtures/declared_cursor/borrowed_tuple_escape.rils");
    assert!(
        eval_value(source).is_err(),
        "local tuple references escaped in AST"
    );
    assert!(
        compile(source).is_err(),
        "local tuple references escaped static checking"
    );
}

fn assert_all_backends(source: &str) {
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    let module = compile(source).unwrap();
    assert_eq!(
        module.execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.execute_value().unwrap(),
        Value::from(rils::value::native_bool(true))
    );
}
