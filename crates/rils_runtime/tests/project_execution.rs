use std::path::PathBuf;

use rils_runtime::{Engine, Value};

#[test]
fn preparing_module_types_preserves_prior_value_conflicts() {
    let source = include_str!("fixtures/conflicting_forward_type.rils");
    let error = Engine::new().eval_value(source).unwrap_err();
    assert!(
        error.to_string().contains("name `Item` is already defined"),
        "{error}"
    );
}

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
    assert!(
        error.contains("function path `api::seed` is private"),
        "{error}"
    );
}

#[test]
fn function_privacy_survives_incremental_engine_evaluation() {
    let mut engine = Engine::new();
    engine
        .eval_value(include_str!(
            "fixtures/function_visibility/declarations.rils"
        ))
        .unwrap();
    let error = engine
        .eval_value(include_str!("fixtures/function_visibility/private.rils"))
        .unwrap_err();
    assert!(error.to_string().contains("private"), "{error}");
    let result = engine
        .eval_value(include_str!("fixtures/function_visibility/public.rils"))
        .unwrap();
    assert_eq!(result.get_cloned::<i32>(), Ok(42));
}
