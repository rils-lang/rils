use rils_bytecode::{BytecodeModule, compile};

#[test]
fn module_declarations_shadow_outer_names_with_distinct_identities() {
    for source in [
        include_str!("fixtures/declaration_shadowing/aliases.rils"),
        include_str!("fixtures/declaration_shadowing/nominal.rils"),
        include_str!("fixtures/declaration_shadowing/modules.rils"),
    ] {
        let interpreted =
            rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let module = compile(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
        }
    }
}

#[test]
fn same_scope_conflicts_and_cross_module_type_mismatches_remain_errors() {
    for source in [
        include_str!("fixtures/declaration_shadowing/duplicate_alias.rils"),
        include_str!("fixtures/declaration_shadowing/duplicate_type.rils"),
        include_str!("fixtures/declaration_shadowing/duplicate_enum.rils"),
        include_str!("fixtures/declaration_shadowing/duplicate_trait.rils"),
        include_str!("fixtures/declaration_shadowing/duplicate_module.rils"),
        include_str!("fixtures/declaration_shadowing/distinct_types.rils"),
        include_str!("fixtures/declaration_shadowing/distinct_traits.rils"),
    ] {
        assert!(rils_runtime::eval_value(source).is_err(), "{source}");
        assert!(compile(source).is_err(), "{source}");
    }
}

#[test]
fn external_module_shadowing_matches_interpreter_vm_and_loaded_bytecode() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/declaration_shadowing/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}
