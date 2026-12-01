use rils_bytecode::{BytecodeModule, compile};

#[test]
fn trait_impl_targets_do_not_reuse_another_concrete_instances_body() {
    let source = include_str!("fixtures/trait_impl_targets/wrong_instance.rils");
    for error in [
        rils_runtime::eval_value(source).unwrap_err().to_string(),
        compile(source)
            .err()
            .expect("wrong Self must fail")
            .to_string(),
    ] {
        assert!(
            error.contains("does not implement required trait"),
            "{error}"
        );
    }
}

#[test]
fn trait_impl_targets_keep_declaration_identity_across_files() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/trait_impl_targets/project/main.rils");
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
fn trait_impl_targets_agree_in_all_backends() {
    for (case, source) in [
        (
            "primitives",
            include_str!("fixtures/trait_impl_targets/primitives.rils"),
        ),
        (
            "containers",
            include_str!("fixtures/trait_impl_targets/containers.rils"),
        ),
        (
            "distinct_instances",
            include_str!("fixtures/trait_impl_targets/distinct_instances.rils"),
        ),
        (
            "references",
            include_str!("fixtures/trait_impl_targets/references.rils"),
        ),
        (
            "foreign_argument",
            include_str!("fixtures/trait_impl_targets/foreign_argument.rils"),
        ),
        (
            "associated",
            include_str!("fixtures/trait_impl_targets/associated.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("{case} interpreter: {error:?}"));
        let compiled = compile(source).unwrap_or_else(|error| panic!("{case} compiler: {error:?}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for (name, value) in [
            ("interpreter", interpreted),
            ("vm", compiled.execute_value().unwrap()),
            ("loaded", loaded.execute_value().unwrap()),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
        }
    }
}
