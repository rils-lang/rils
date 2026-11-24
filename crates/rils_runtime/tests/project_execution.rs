use std::path::PathBuf;

use rils_runtime::{Engine, Value};

#[test]
fn retained_module_functions_cannot_acquire_a_later_parent_binding() {
    let mut engine = Engine::new();
    engine
        .eval_value(
            "mod child { pub fn read() -> i32 { future } pub fn path() -> i32 { crate::future } }",
        )
        .unwrap();
    engine.eval_value("let future = 42;").unwrap();
    for expr in [
        "child::read()",
        "child::path()",
        "mod other { fn read() -> i32 { future } } other::read()",
    ] {
        let error = engine.eval_value(expr).unwrap_err();
        assert!(error.to_string().contains("future"), "{expr}: {error}");
    }
    assert_eq!(
        engine
            .eval_value("fn read() -> i32 { future } read()")
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
}

#[test]
fn a_retained_engine_checks_the_current_kind_of_a_rebound_name() {
    let mut engine = Engine::new();
    engine.eval_value("pub fn current() -> i32 { 1 }").unwrap();
    engine.eval_value("let current = 2;").unwrap();
    let error = engine
        .eval_value("mod reader { use crate::current as value; }")
        .unwrap_err();
    assert!(error.to_string().contains("private"), "{error}");
    engine.eval_value("pub fn current() -> i32 { 3 }").unwrap();
    let value = engine
        .eval_value("mod reader { pub fn read() -> i32 { crate::current() } } reader::read()")
        .unwrap();
    assert_eq!(value.get_cloned::<i32>(), Ok(3));
}

#[test]
fn project_entry_cannot_import_a_file_with_executable_initializers() {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/module_initializer_order/src/main.rils");
    let error = Engine::new().eval_file_value(entry).unwrap_err();
    assert!(
        error.to_string().contains("cannot import script"),
        "{error}"
    );
    assert!(error.to_string().contains("consumer.rils"), "{error}");
}

#[test]
fn a_prepared_function_can_read_its_modules_static_before_the_module_statement() {
    let source = include_str!("fixtures/forward_value_read.rils");
    assert_eq!(
        Engine::new()
            .eval_value(source)
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
}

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

#[test]
fn a_retained_engine_can_reference_previous_constants_and_mutate_a_static() {
    let mut engine = Engine::new();
    engine.eval_value("const START: u8 = 40;").unwrap();
    engine.eval_value("static mut COUNT: u8 = START;").unwrap();
    engine.eval_value("COUNT = COUNT + 2u8;").unwrap();
    assert_eq!(
        engine.eval_value("COUNT").unwrap().get_cloned::<u8>(),
        Ok(42)
    );
}
