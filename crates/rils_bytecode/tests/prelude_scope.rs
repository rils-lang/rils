use rils_bytecode::{BytecodeModule, compile};

#[test]
fn prelude_scope_root_types_keep_source_and_native_identities() {
    check(include_str!("fixtures/prelude_scope/structs.rils"));
}

#[test]
fn prelude_scope_root_enums_keep_variant_identity() {
    check(include_str!("fixtures/prelude_scope/enums.rils"));
}

#[test]
fn prelude_scope_root_aliases_keep_lexical_identity() {
    check(include_str!("fixtures/prelude_scope/aliases.rils"));
}

#[test]
fn prelude_scope_root_traits_keep_native_contracts() {
    check(include_str!("fixtures/prelude_scope/traits.rils"));
}

#[test]
fn prelude_scope_explicit_variants_shadow_implicit_constructors() {
    check(include_str!("fixtures/prelude_scope/variants.rils"));
    check(include_str!("fixtures/prelude_scope/variants_glob.rils"));
}

#[test]
fn prelude_scope_source_functions_shadow_implicit_constructors() {
    check(include_str!("fixtures/prelude_scope/functions.rils"));
}

#[test]
fn prelude_scope_root_types_cross_files_and_native_storage() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/prelude_scope/project/main.rils");
    let compiled = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::Engine::new().eval_file_value(&entry).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

fn check(source: &str) {
    let compiled = compile(source).unwrap_or_else(|error| panic!("compiler: {error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, result) in [
        (
            "interpreter",
            rils_runtime::eval_value(source).map_err(|error| error.to_string()),
        ),
        (
            "VM",
            compiled.execute_value().map_err(|error| error.to_string()),
        ),
        (
            "loaded VM",
            loaded.execute_value().map_err(|error| error.to_string()),
        ),
    ] {
        let value = result.unwrap_or_else(|error| panic!("{backend}: {error}"));
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}
