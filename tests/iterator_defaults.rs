use rils::{BytecodeModule, Value, compile, eval_value};

#[test]
fn declared_defaults_preserve_receiver_types_places_and_trait_identity() {
    for (name, source) in [
        (
            "native receiver types and places",
            include_str!("fixtures/declared_defaults_native.rils"),
        ),
        (
            "qualified and aliased trait calls",
            include_str!("fixtures/declared_defaults_qualified.rils"),
        ),
        (
            "user trait identity and inherent priority",
            include_str!("fixtures/declared_defaults_identity.rils"),
        ),
        (
            "associated item projection",
            include_str!("fixtures/declared_defaults_associated_item.rils"),
        ),
    ] {
        let expected = Value::from(rils::value::native_bool(true));
        assert_eq!(eval_value(source).unwrap(), expected, "interpreter: {name}");
        let compiled = compile(source).unwrap();
        assert_eq!(compiled.execute_value().unwrap(), expected, "VM: {name}");
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        assert_eq!(
            loaded.execute_value().unwrap(),
            expected,
            "loaded VM: {name}"
        );
    }
}

#[test]
fn declared_defaults_preserve_borrow_rules_and_reject_ambiguous_traits() {
    for (source, diagnostic) in [
        (
            include_str!("fixtures/declared_defaults_shared_mutation.rils"),
            None,
        ),
        (
            include_str!("fixtures/declared_defaults_ambiguous.rils"),
            Some("ambiguous"),
        ),
        (
            include_str!("fixtures/declared_defaults_qualified_owned.rils"),
            None,
        ),
    ] {
        let interpreted = eval_value(source)
            .err()
            .unwrap_or_else(|| panic!("invalid default call should be rejected:\n{source}"));
        let compiled = compile(source)
            .err()
            .unwrap_or_else(|| panic!("invalid default call should not compile:\n{source}"));
        if let Some(diagnostic) = diagnostic {
            assert!(
                interpreted.to_string().contains(diagnostic),
                "{interpreted}"
            );
            assert!(compiled.to_string().contains(diagnostic), "{compiled}");
        }
    }
}

#[test]
fn default_chains_check_nested_borrows_and_callback_receivers() {
    for (source, diagnostic) in [
        (
            include_str!("fixtures/declared_defaults_borrowed_callback.rils"),
            "bound method values cannot capture a local reference",
        ),
        (
            include_str!("fixtures/declared_defaults_active_item.rils"),
            "while it is referenced",
        ),
    ] {
        let interpreted = eval_value(source)
            .expect_err("invalid default chain must be rejected before interpretation");
        let compiled = compile(source)
            .err()
            .unwrap_or_else(|| panic!("invalid default chain should not compile:\n{source}"));
        for error in [interpreted.to_string(), compiled.to_string()] {
            assert!(error.contains(diagnostic), "{error}");
        }
    }
}

#[test]
fn iterator_callbacks_preserve_direct_bound_and_captured_function_signatures() {
    let source = include_str!("fixtures/iterator_callback_signatures.rils");
    let expected = Value::from(rils::value::native_bool(true));
    assert_eq!(eval_value(source).unwrap(), expected);
    let compiled = compile(source).unwrap();
    assert_eq!(compiled.execute_value().unwrap(), expected);
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.execute_value().unwrap(), expected);
}

#[test]
fn trait_path_next_matches_interpreter_vm_and_loaded_bytecode() {
    for source in [
        include_str!("fixtures/trait_path_owned_iterator.rils"),
        include_str!("fixtures/trait_path_borrowed_iterator.rils"),
    ] {
        assert_eq!(
            eval_value(source).unwrap(),
            Value::from(rils::value::native_i32(42))
        );
        let compiled = compile(source).unwrap();
        assert_eq!(
            compiled.execute_value().unwrap(),
            Value::from(rils::value::native_i32(42))
        );
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        assert_eq!(
            loaded.execute_value().unwrap(),
            Value::from(rils::value::native_i32(42))
        );
    }
}

#[test]
fn user_iterator_trait_path_preserves_its_impl() {
    let source = include_str!("fixtures/trait_path_user_iterator.rils");
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_i32(42))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_i32(42))
    );
}

#[test]
fn same_name_trait_paths_select_the_requested_impl() {
    let source = include_str!("fixtures/trait_path_same_name.rils");
    assert_eq!(
        eval_value(source).unwrap(),
        Value::from(rils::value::native_i32(42))
    );
    assert_eq!(
        compile(source).unwrap().execute_value().unwrap(),
        Value::from(rils::value::native_i32(42))
    );
}

#[test]
fn overridden_iterator_default_matches_interpreter_and_vm() {
    let source = include_str!("fixtures/iterator_default_override.rils");
    let expected = Value::from(rils::value::native_usize(42));
    assert_eq!(eval_value(source).unwrap(), expected);
    assert_eq!(compile(source).unwrap().execute_value().unwrap(), expected);
    let mismatched = source.replace("fn count(self) -> usize", "fn count(self) -> i32");
    assert!(compile(&mismatched).is_err());
}

#[test]
fn iterator_default_bodies_match_interpreter_and_vm() {
    let source = include_str!("fixtures/iterator_default_methods.rils");
    let expected = Value::from(rils::value::native_i32(42));
    assert_eq!(eval_value(source).unwrap(), expected);
    let compiled = compile(source).unwrap();
    assert_eq!(compiled.execute_value().unwrap(), expected);
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.execute_value().unwrap(), expected);
}

#[test]
fn user_trait_default_bodies_apply_to_multiple_implementations() {
    let source = include_str!("fixtures/trait_default_methods.rils");
    let expected = Value::from(rils::value::native_i32(16));
    assert_eq!(eval_value(source).unwrap(), expected);
    assert_eq!(compile(source).unwrap().execute_value().unwrap(), expected);
}
