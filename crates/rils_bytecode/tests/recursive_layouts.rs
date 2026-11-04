use rils_bytecode::{BytecodeModule, compile};

#[test]
fn invalid_inline_layouts_fail_before_evaluation_or_bytecode_generation() {
    for source in [
        include_str!("fixtures/recursive_layouts/generic.rils"),
        include_str!("fixtures/recursive_layouts/growing.rils"),
        include_str!("fixtures/recursive_layouts/enumeration.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
        let compiled = compile(source)
            .err()
            .expect("invalid inline layout")
            .to_string();
        for error in [interpreted, compiled] {
            assert!(error.contains("infinite inline size"), "{source}\n{error}");
        }
    }
}

#[test]
fn finite_nesting_unused_parameters_and_indirected_enums_execute_in_all_backends() {
    let source = include_str!("fixtures/recursive_layouts/finite.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }
}

#[test]
fn previous_evaluations_keep_generic_layout_dependencies() {
    let mut engine = rils_runtime::Engine::new();
    engine
        .eval_value(include_str!(
            "fixtures/recursive_layouts/incremental_declaration.rils"
        ))
        .unwrap();
    let error = engine
        .eval_value(include_str!(
            "fixtures/recursive_layouts/incremental_cycle.rils"
        ))
        .unwrap_err();
    assert!(
        error.to_string().contains("infinite inline size"),
        "{error}"
    );
}

#[test]
fn recursive_sequence_headers_and_children_execute_in_all_backends() {
    let source = include_str!("fixtures/recursive_layouts/deferred_sequence.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(source).unwrap(),
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<usize>(), Ok(0));
    }
}

#[test]
fn recursive_collection_matrix_executes_in_all_backends() {
    for (name, source) in [
        ("tree", include_str!("fixtures/recursive_layouts/tree.rils")),
        ("map", include_str!("fixtures/recursive_layouts/map.rils")),
        (
            "mutual",
            include_str!("fixtures/recursive_layouts/mutual.rils"),
        ),
        (
            "growing",
            include_str!("fixtures/recursive_layouts/growing_sequence.rils"),
        ),
    ] {
        let interpreted =
            rils_runtime::eval_value(source).unwrap_or_else(|e| panic!("{name} interpreter: {e}"));
        let module = compile(source).unwrap_or_else(|e| panic!("{name} compile: {e}"));
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for result in [
            Ok(interpreted),
            module.execute_value(),
            loaded.execute_value(),
        ] {
            let value = result.unwrap_or_else(|e| panic!("{name} execute: {e}"));
            assert_eq!(value.get_cloned::<i32>(), Ok(42), "{name}");
        }
    }
}
