use std::path::PathBuf;

use rils_runtime::{Engine, Value};

#[test]
fn eval_file_loads_external_modules() {
    let entry =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/module_tree/main.rils");
    let value = Engine::new()
        .eval_file_value(entry)
        .expect("fixture module tree should execute");

    assert_eq!(value, Value::from(rils_execution::value::native_i32(42)));
}

#[test]
fn default_method_binding_does_not_export_private_helpers() {
    let source = include_str!("fixtures/trait_default_private.rils");
    let error = Engine::new().eval_value(source).unwrap_err().to_string();
    assert!(error.contains("no public member `seed`"), "{error}");
}
