use rils_bytecode::{BytecodeModule, compile};

#[test]
fn clone_through_a_shared_receiver_cannot_duplicate_mutable_references() {
    for (name, source) in [
        (
            "trait call",
            include_str!("fixtures/shared_clone_permissions/trait_call_mutable.rils"),
        ),
        (
            "qualified trait call",
            include_str!("fixtures/shared_clone_permissions/ufcs_mutable.rils"),
        ),
        (
            "type and trait aliases",
            include_str!("fixtures/shared_clone_permissions/alias_mutable.rils"),
        ),
        (
            "aliased trait call",
            include_str!("fixtures/shared_clone_permissions/aliased_trait_call_mutable.rils"),
        ),
    ] {
        let compiler_error = compile(source)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted {name}"))
            .to_string();
        assert!(
            (compiler_error.contains("clone") && compiler_error.contains("mutable reference"))
                || compiler_error.contains("does not implement required trait `Clone`"),
            "{name}: {compiler_error}"
        );

        let interpreter_error = rils_runtime::eval_value(source)
            .err()
            .unwrap_or_else(|| panic!("interpreter accepted {name}"))
            .to_string();
        assert!(
            (interpreter_error.contains("shared")
                && interpreter_error.contains("mutable reference"))
                || interpreter_error.contains("does not implement required trait `Clone`"),
            "{name}: {interpreter_error}"
        );
    }
}

#[test]
fn shared_clone_and_inherent_clone_preserve_valid_operations() {
    for (name, source) in [
        (
            "shared reference and aliases",
            include_str!("fixtures/shared_clone_permissions/valid_trait_calls.rils"),
        ),
        (
            "same-named inherent method",
            include_str!("fixtures/shared_clone_permissions/inherent_clone.rils"),
        ),
        (
            "qualified standard trait shadowed in a module",
            include_str!("fixtures/shared_clone_permissions/shadowed_standard_clone.rils"),
        ),
        (
            "consuming inherent method returning Self",
            include_str!("fixtures/shared_clone_permissions/inherent_clone_owned.rils"),
        ),
        (
            "owned mutable reference path",
            include_str!("fixtures/shared_clone_permissions/mutable_path.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<i32>(), Ok(42), "{name}");
        }
    }
}

#[test]
fn generic_clone_is_checked_for_the_concrete_instance() {
    let source = include_str!("fixtures/shared_clone_permissions/generic_mutable.rils");
    let interpreted_error = rils_runtime::eval_value(source)
        .expect_err("interpreter accepted mutable reference extraction")
        .to_string();
    assert!(
        (interpreted_error.contains("shared") && interpreted_error.contains("mutable reference"))
            || interpreted_error.contains("does not implement required trait `Clone`"),
        "{interpreted_error}"
    );

    let error = compile(source)
        .err()
        .expect("concrete mutable reference must be rejected");
    assert!(
        (error.message.contains("clone") && error.message.contains("mutable reference"))
            || error
                .message
                .contains("does not implement required trait `Clone`"),
        "{error:?}"
    );
}

#[test]
fn manual_clone_can_drop_mutable_references_without_extracting_them() {
    for (name, source) in [
        (
            "method",
            include_str!("fixtures/shared_clone_permissions/manual_clone_method.rils"),
        ),
        (
            "trait and qualified calls",
            include_str!("fixtures/shared_clone_permissions/manual_clone_trait.rils"),
        ),
        (
            "generic call",
            include_str!("fixtures/shared_clone_permissions/manual_clone_generic.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<i32>(), Ok(42), "{name}");
        }
    }
}

#[test]
fn nested_option_clone_calls_user_implementation() {
    let source = include_str!("fixtures/shared_clone_permissions/manual_clone_nested.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }
}

#[test]
fn manual_clone_cannot_extract_mutable_references() {
    let source = include_str!("fixtures/shared_clone_permissions/manual_clone_invalid.rils");
    let error = rils_runtime::eval_value(source)
        .expect_err("interpreter accepted mutable reference extraction")
        .to_string();
    assert!(
        error.contains("mutable reference")
            || error.contains("cannot move")
            || error.contains("Clone"),
        "{error}"
    );

    match compile(source) {
        Err(error) => assert!(
            error.message.contains("mutable reference")
                || error.message.contains("cannot move")
                || error.message.contains("Clone"),
            "{error:?}"
        ),
        Ok(compiled) => {
            let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
            for result in [compiled.execute_value(), loaded.execute_value()] {
                let error = result.expect_err("VM accepted mutable reference extraction");
                let message = error.to_string();
                assert!(
                    message.contains("mutable reference") || message.contains("cannot move"),
                    "{message}"
                );
            }
        }
    }
}

#[test]
fn consuming_inherent_clone_moves_its_receiver() {
    let source =
        include_str!("fixtures/shared_clone_permissions/inherent_clone_use_after_move.rils");
    let error = compile(source)
        .err()
        .expect("use after move must be rejected");
    assert!(error.message.contains("moved"), "{error:?}");
    let error = rils_runtime::eval_value(source).expect_err("interpreter accepted use after move");
    assert!(error.to_string().contains("moved"), "{error:?}");
}
