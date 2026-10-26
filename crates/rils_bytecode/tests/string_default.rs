use rils_bytecode::{BytecodeModule, compile};
use rils_execution::Type;

fn assert_backends(name: &str, source: &str, expected: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{name}, interpreter: {error}"));
    let module = compile(source).unwrap_or_else(|error| panic!("{name}, compile: {error}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let executed = module
        .execute_value()
        .unwrap_or_else(|error| panic!("{name}, VM: {error}"));
    let reloaded = loaded
        .execute_value()
        .unwrap_or_else(|error| panic!("{name}, loaded VM: {error}"));
    for (backend, value) in [
        ("interpreter", interpreted),
        ("VM", executed),
        ("loaded VM", reloaded),
    ] {
        assert_eq!(
            Type::of_value(&value),
            Some(Type::String),
            "{name}, {backend}"
        );
        assert!(
            !value.is_copy(),
            "{name}, {backend}: string must remain non-Copy"
        );
        assert_eq!(
            value.get_cloned::<String>().as_deref(),
            Ok(expected),
            "{name}, {backend}"
        );
    }
}

#[test]
fn string_default_is_callable_through_associated_and_trait_paths() {
    assert_backends(
        "paths",
        include_str!("fixtures/string_default/paths.rils"),
        "",
    );
}

#[test]
fn string_default_preserves_type_and_trait_aliases() {
    assert_backends(
        "aliases",
        include_str!("fixtures/string_default/aliases.rils"),
        "",
    );
}

#[test]
fn nested_string_defaults_have_independent_storage() {
    assert_backends(
        "nested",
        include_str!("fixtures/string_default/nested.rils"),
        "head",
    );
}

#[test]
fn derived_default_calls_the_string_declaration_for_nested_fields() {
    assert_backends(
        "derived",
        include_str!("fixtures/string_default/derived.rils"),
        "title",
    );
}

#[test]
fn default_strings_satisfy_generic_parameter_bounds() {
    assert_backends(
        "bound",
        include_str!("fixtures/string_default/bound.rils"),
        "",
    );
}

#[test]
fn default_strings_are_moved_instead_of_implicitly_copied() {
    let source = include_str!("fixtures/string_default/moved.rils");
    let runtime_error = rils_runtime::eval_value(source).unwrap_err().to_string();
    assert!(runtime_error.contains("moved"), "{runtime_error}");
    let compile_error = compile(source)
        .err()
        .expect("using a moved string must fail compilation")
        .to_string();
    assert!(compile_error.contains("moved"), "{compile_error}");
}
