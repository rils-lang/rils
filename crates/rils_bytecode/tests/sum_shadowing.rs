use rils_bytecode::{BytecodeModule, compile};

#[test]
fn user_sum_names_keep_module_identity_across_backends() {
    for source in [
        include_str!("fixtures/sum_shadowing/structs.rils"),
        include_str!("fixtures/sum_shadowing/enums.rils"),
        include_str!("fixtures/sum_shadowing/aliases.rils"),
    ] {
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler: {error}\n{source}"));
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
            let value = result.unwrap_or_else(|error| panic!("{backend}: {error}\n{source}"));
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
        }
    }
}

#[test]
fn sum_names_keep_identity_across_file_boundaries() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sum_shadowing/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let compiled = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn sum_names_still_validate_the_resolved_declarations_generic_arity() {
    for source in [
        include_str!("fixtures/sum_shadowing/invalid_option.rils"),
        include_str!("fixtures/sum_shadowing/invalid_result.rils"),
        include_str!("fixtures/sum_shadowing/invalid_user.rils"),
        include_str!("fixtures/sum_shadowing/invalid_alias.rils"),
    ] {
        assert!(compile(source).is_err(), "compiler accepted {source}");
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter accepted {source}"
        );
    }
}
