use rils_bytecode::{BytecodeModule, compile, compile_file};

#[test]
fn generic_shared_projection_allows_safe_instances() {
    for source in [
        include_str!("fixtures/generic_shared_projection/valid.rils"),
        include_str!("fixtures/generic_shared_projection/identity.rils"),
        include_str!("fixtures/generic_shared_projection/deref_valid.rils"),
        include_str!("fixtures/generic_shared_projection/clone_valid.rils"),
        include_str!("fixtures/generic_shared_projection/clone_method_valid.rils"),
        include_str!("fixtures/generic_shared_projection/generic_method_valid.rils"),
        include_str!("fixtures/generic_shared_projection/local_generic_valid.rils"),
    ] {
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
}

#[test]
fn generic_dereference_cannot_extract_a_mutable_reference() {
    let source = include_str!("fixtures/generic_shared_projection/deref_invalid.rils");
    let error = compile(source)
        .err()
        .expect("mutable reference must be rejected");
    assert!(
        error.message.contains("cannot extract a mutable reference")
            || error
                .message
                .contains("does not implement required trait `Copy`"),
        "{error:?}"
    );
    let error = rils_runtime::eval_value(source).expect_err("interpreter must reject extraction");
    assert!(
        error.to_string().contains("mutable reference") || error.to_string().contains("Copy"),
        "{error:?}"
    );
}

#[test]
fn generic_clone_cannot_extract_mutable_references() {
    for (source, _expression) in [
        (
            include_str!("fixtures/generic_shared_projection/clone_invalid.rils"),
            "Clone::clone(input)",
        ),
        (
            include_str!("fixtures/generic_shared_projection/clone_method_invalid.rils"),
            "input.clone()",
        ),
    ] {
        let error = compile(source)
            .err()
            .expect("mutable reference clone must be rejected");
        assert!(
            error.message.contains("cannot clone a mutable reference")
                || error
                    .message
                    .contains("does not implement required trait `Clone`"),
            "{error:?}"
        );
        let error = rils_runtime::eval_value(source).expect_err("interpreter must reject cloning");
        assert!(
            error.to_string().contains("mutable reference") || error.to_string().contains("Clone"),
            "{error:?}"
        );
    }
}

#[test]
fn generic_shared_projection_rejects_mutable_reference_instances() {
    for source in [
        include_str!("fixtures/generic_shared_projection/invalid.rils"),
        include_str!("fixtures/generic_shared_projection/multiple_instances.rils"),
        include_str!("fixtures/generic_shared_projection/generic_method_invalid.rils"),
        include_str!("fixtures/generic_shared_projection/generic_method_param_invalid.rils"),
        include_str!("fixtures/generic_shared_projection/local_generic_invalid.rils"),
    ] {
        let error = compile(source)
            .err()
            .expect("mutable reference must be rejected");
        assert!(
            error.message.contains("cannot extract a mutable reference")
                || error
                    .message
                    .contains("does not implement required trait `Copy`"),
            "{error:?}"
        );
        let error =
            rils_runtime::eval_value(source).expect_err("interpreter must reject extraction");
        assert!(
            error.to_string().contains("mutable reference") || error.to_string().contains("Copy"),
            "{error:?}"
        );
    }
}

#[test]
fn generic_shared_projection_preserves_cross_file_function_identity() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_shared_projection");
    let valid = fixtures.join("project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&valid).unwrap();
    let module = compile_file(&valid).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }

    let invalid = fixtures.join("project_invalid/main.rils");
    let error = compile_file(&invalid)
        .err()
        .expect("cross-file mutable reference must be rejected");
    assert!(
        error.message.contains("cannot extract a mutable reference")
            || error
                .message
                .contains("does not implement required trait `Copy`"),
        "{error:?}"
    );
    assert_ne!(error.span.source, rils_frontend::SourceId::UNKNOWN);
    let error = rils_runtime::Engine::new()
        .eval_file_value(&invalid)
        .expect_err("interpreter must reject extraction");
    assert!(
        error.to_string().contains("mutable reference") || error.to_string().contains("Copy"),
        "{error:?}"
    );
}
