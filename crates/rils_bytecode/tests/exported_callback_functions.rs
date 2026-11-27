use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::eval_value;

#[test]
fn exported_free_functions_accept_stateful_and_multi_argument_callbacks() {
    let source = include_str!("fixtures/exported_callback_functions.rils");
    let expected = eval_value(source).expect("interpreter calls exported Rust function");
    let module = compile(source).expect("VM compiles exported Rust function");
    assert_eq!(module.execute_value().unwrap(), expected);
    for bytes in [module.to_bytes(), module.to_stripped_bytes()] {
        let restored = BytecodeModule::from_bytes(&bytes.unwrap()).unwrap();
        assert_eq!(restored.execute_value().unwrap(), expected);
    }
}

#[test]
fn exported_free_function_callback_errors_keep_their_source_span() {
    let source = "fn fail(value: i32) -> i32 { let absent: Option<i32> = None; absent.unwrap() } core::ops::apply_twice(1, fail)";
    let interpreted = eval_value(source).unwrap_err();
    let module = compile(source).unwrap();
    let full = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&module.to_stripped_bytes().unwrap()).unwrap();
    assert!(interpreted.to_string().contains("unwrap"));
    for image in [module, full] {
        let error = image.execute_value().unwrap_err();
        assert!(error.message.contains("unwrap"));
        assert_eq!(error.span, interpreted.span());
    }
    assert!(
        stripped
            .execute_value()
            .unwrap_err()
            .message
            .contains("unwrap")
    );
}

#[test]
fn exported_free_function_callbacks_count_toward_vm_budget() {
    let source = "fn spin(value: i32) -> i32 { loop {} } core::ops::apply_twice(1, spin)";
    let error = compile(source)
        .unwrap()
        .execute_value_with_limit(64)
        .unwrap_err();
    assert!(error.message.contains("step limit"));
}
