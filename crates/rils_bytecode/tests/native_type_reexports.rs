use rils_bytecode::{BytecodeModule, compile};

fn check(source: &str) {
    let compiled = compile(source).unwrap_or_else(|error| panic!("compiler: {error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(source).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn child_imports_the_later_parent_type_in_both_backends() {
    check(include_str!("fixtures/native_type_reexports/forward.rils"));
}

#[test]
fn native_type_reexports_keep_alias_chains_and_source_shadowing() {
    check(include_str!("fixtures/native_type_reexports/aliases.rils"));
}

#[test]
fn native_type_reexports_deduplicate_the_same_declaration() {
    check(include_str!(
        "fixtures/native_type_reexports/duplicate.rils"
    ));
}

#[test]
fn native_type_reexports_reject_different_declarations_with_the_same_alias() {
    let source = include_str!("fixtures/native_type_reexports/ambiguous.rils");
    for error in [
        compile(source)
            .err()
            .expect("ambiguous re-export")
            .to_string(),
        rils_runtime::eval_value(source).unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("Items")
                && (error.contains("ambiguous public re-export")
                    || error.contains("already defined")),
            "{error}"
        );
    }
}

#[test]
fn native_type_reexports_cross_files_in_both_backends() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native_type_reexports");
    for path in ["project/main.rils", "forward_project/src/main.rils"] {
        let entry = root.join(path);
        let compiled = rils_bytecode::compile_file(&entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::Engine::new().eval_file_value(&entry).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{path}");
        }
    }
}
