use rils_bytecode::{BytecodeModule, compile};

#[test]
fn concrete_generic_bindings_reach_function_bodies_in_all_backends() {
    for source in [
        include_str!("fixtures/generic_bindings/defaults.rils"),
        include_str!("fixtures/generic_bindings/recursive.rils"),
        include_str!("fixtures/generic_bindings/traits.rils"),
        include_str!("fixtures/generic_bindings/methods.rils"),
        include_str!("fixtures/generic_bindings/projections.rils"),
        include_str!("fixtures/generic_bindings/iterators.rils"),
        include_str!("fixtures/generic_bindings/conditional.rils"),
        include_str!("fixtures/generic_bindings/conditional_parameterized.rils"),
        include_str!("fixtures/generic_bindings/conditional_copy.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn conditional_copy_checks_bounds_fields_and_every_variant() {
    for (source, expected) in [
        (
            include_str!("fixtures/generic_bindings/conditional_copy_move.rils"),
            "moved",
        ),
        (
            include_str!("fixtures/generic_bindings/conditional_copy_inactive.rils"),
            "moved",
        ),
        (
            include_str!("fixtures/generic_bindings/conditional_copy_phantom.rils"),
            "moved",
        ),
        (
            include_str!("fixtures/generic_bindings/conditional_copy_bad_field.rils"),
            "non-Copy fields",
        ),
        (
            include_str!("fixtures/generic_bindings/conditional_copy_bad_clone.rils"),
            "supertrait `Clone`",
        ),
    ] {
        let error = compile(source).err().expect(source);
        assert!(error.to_string().contains(expected), "{error:?}");
        let error = rils_runtime::eval_value(source).unwrap_err();
        assert!(error.to_string().contains(expected), "{error:?}");
    }
}

#[test]
fn generic_instantiation_errors_report_the_call_site() {
    for (source, message) in [
        (
            include_str!("fixtures/generic_bindings/unresolved.rils"),
            "cannot infer concrete type argument",
        ),
        (
            include_str!("fixtures/generic_bindings/arity.rils"),
            "expects 1 type arguments",
        ),
        (
            include_str!("fixtures/generic_bindings/conflict.rils"),
            "bool",
        ),
        (
            include_str!("fixtures/generic_bindings/bounds.rils"),
            "does not implement",
        ),
        (
            include_str!("fixtures/generic_bindings/copy_bound.rils"),
            "Copy",
        ),
        (
            include_str!("fixtures/generic_bindings/growing.rils"),
            "instantiation limit",
        ),
        (
            include_str!("fixtures/generic_bindings/conditional_rejected.rils"),
            "does not implement",
        ),
        (
            include_str!("fixtures/generic_bindings/method_unknown.rils"),
            "cannot infer concrete type argument",
        ),
        (
            include_str!("fixtures/generic_bindings/method_bounds.rils"),
            "Copy",
        ),
    ] {
        let error = compile(source).err().expect(source);
        assert!(error.message.contains(message), "{error:?}");
        assert!(
            error.span.start < error.span.end && error.span.end <= source.len(),
            "{error:?}"
        );
    }
}

#[test]
fn generic_instances_keep_cross_file_declarations_and_aliases() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_bindings/project/main.rils");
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
fn instances_are_cached_and_unused_templates_are_not_serialized() {
    let module = compile(include_str!("fixtures/generic_bindings/cache.rils")).unwrap();
    assert_eq!(
        module.function_count(),
        2,
        "i32 and bool instances, excluding entry"
    );
    assert_eq!(
        BytecodeModule::from_bytes(&module.to_bytes().unwrap())
            .unwrap()
            .function_count(),
        2
    );
    assert_eq!(
        module.execute_value().unwrap().get_cloned::<bool>(),
        Ok(true)
    );
}

#[test]
fn generic_method_instances_are_cached_per_owner() {
    let module = compile(include_str!("fixtures/generic_bindings/method_cache.rils")).unwrap();
    assert_eq!(
        module.function_count(),
        4,
        "two owners, two used methods each"
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.function_count(), 4);
    assert_eq!(
        loaded.execute_value().unwrap().get_cloned::<bool>(),
        Ok(true)
    );
}

#[test]
fn conditional_methods_reject_unsatisfied_receivers_in_both_backends() {
    let source = include_str!("fixtures/generic_bindings/conditional_method_rejected.rils");
    let compiled = compile(source).err().expect("unsatisfied method receiver");
    let interpreted = rils_runtime::eval_value(source).expect_err("unsatisfied method receiver");
    assert!(compiled.message.contains("required trait"), "{compiled:?}");
    assert!(
        interpreted.to_string().contains("required trait"),
        "{interpreted:?}"
    );
}
