use rils_bytecode::{BytecodeModule, compile};

#[test]
fn concrete_layouts_enforce_phantom_bounds_and_inactive_variants() {
    let source = include_str!("fixtures/generic_bindings/copy_policy.rils");
    let mut interpreter = rils_runtime::Engine::new();
    interpreter.eval_value(source).unwrap();
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for (function, expected) in [
        ("number", true),
        ("text", false),
        ("empty_number", true),
        ("empty_text", false),
        ("restricted_integer", true),
        ("restricted_float", false),
    ] {
        for value in [
            interpreter.eval_value(&format!("{function}()")).unwrap(),
            module.call_value(function, vec![]).unwrap(),
            loaded.call_value(function, vec![]).unwrap(),
        ] {
            assert_eq!(value.is_copy(), expected, "{function}");
        }
    }
}

#[test]
fn conditional_copy_keeps_trait_aliases_across_modules() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_bindings/copy_project/main.rils");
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

#[test]
fn generic_body_cannot_assume_unbounded_parameters_are_copy() {
    for source in [
        include_str!("fixtures/generic_bindings/copy_unbounded.rils"),
        include_str!("fixtures/generic_bindings/copy_callable_move.rils"),
    ] {
        let analysis = rils_frontend::analysis::analyze(source).unwrap();
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("moved"))
        );
        assert!(compile(source).err().unwrap().message.contains("moved"));
        assert!(
            rils_runtime::eval_value(source)
                .unwrap_err()
                .to_string()
                .contains("moved")
        );
    }
}

#[test]
fn generic_ownership_analysis_uses_previous_evaluation_declarations() {
    let mut engine = rils_runtime::Engine::new();
    engine
        .eval_value(include_str!("fixtures/generic_bindings/copy_policy.rils"))
        .unwrap();
    assert_eq!(
        engine
            .eval_value(include_str!(
                "fixtures/generic_bindings/copy_incremental.rils"
            ))
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
}
