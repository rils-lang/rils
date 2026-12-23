use rils_bytecode::{BytecodeModule, compile};

#[test]
fn declaration_owned_blanket_calls_agree_in_all_backends() {
    let mut failures = Vec::new();
    for (name, source) in [
        (
            "method UFCS alias and for",
            include_str!("fixtures/builtin_impls/calls.rils"),
        ),
        (
            "generic bounds and associated projections",
            include_str!("fixtures/builtin_impls/generic_projections.rils"),
        ),
        (
            "inherent method precedence",
            include_str!("fixtures/builtin_impls/inherent.rils"),
        ),
        (
            "trait identity",
            include_str!("fixtures/builtin_impls/shadowed_traits.rils"),
        ),
        (
            "owned receiver",
            include_str!("fixtures/builtin_impls/ownership.rils"),
        ),
        (
            "borrowed cursor provenance",
            include_str!("fixtures/builtin_impls/borrowed_cursor.rils"),
        ),
        (
            "bound and UFCS function values",
            include_str!("fixtures/builtin_impls/function_values.rils"),
        ),
        (
            "same-name callable field",
            include_str!("fixtures/builtin_impls/function_field.rils"),
        ),
    ] {
        let mut record = |backend: &str, result: Result<rils_execution::Value, String>| match result
        {
            Ok(value) if value.get_cloned::<bool>() == Ok(true) => {}
            Ok(value) => failures.push(format!("{name}, {backend}: expected true, got {value:?}")),
            Err(error) => failures.push(format!("{name}, {backend}: {error}")),
        };
        record(
            "interpreter",
            rils_runtime::eval_value(source).map_err(|error| error.to_string()),
        );
        match compile(source) {
            Ok(module) => {
                record(
                    "VM",
                    module.execute_value().map_err(|error| error.to_string()),
                );
                let loaded = module
                    .to_bytes()
                    .and_then(|bytes| BytecodeModule::from_bytes(&bytes))
                    .map_err(|error| error.to_string())
                    .and_then(|loaded| loaded.execute_value().map_err(|error| error.to_string()));
                record("serialized VM", loaded);
            }
            Err(error) => record("compile", Err(error.to_string())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn blanket_body_is_an_ordinary_function_registered_for_dynamic_trait_calls() {
    use rils_compiler::mir::{MirInstruction, MirTerminator};
    let source = include_str!("fixtures/builtin_impls/calls.rils");
    let declaration = rils_builtins::BUILTIN_IMPLS
        .iter()
        .find(|declaration| {
            declaration.module == "core::iter" && declaration.id.contains("IntoIterator")
        })
        .unwrap();
    let name = rils_frontend::builtin_impl_function_name(declaration.id, "into_iter");
    let mir = rils_compiler::compile(source).unwrap();
    let (function_id, function) = mir
        .functions
        .iter()
        .enumerate()
        .find(|(_, function)| {
            function.name.contains(&name)
                && function.parameter_types == [rils_frontend::Type::named("Counter")]
        })
        .expect("blanket method must instantiate its declaration body for Counter");
    assert!(
        function.blocks.iter().any(
            |block| block.instructions.iter().any(|instruction| matches!(
                instruction.instruction,
                MirInstruction::TakeLocal { local: 0, .. }
            ))
        )
    );
    assert!(function.blocks.iter().any(|block| {
        block
            .terminator
            .as_ref()
            .is_some_and(|terminator| matches!(terminator.terminator, MirTerminator::Return(_)))
    }));
    assert!(mir.functions.iter().any(|function| function.blocks.iter().any(|block|
        block.instructions.iter().any(|instruction|
            matches!(instruction.instruction, MirInstruction::Call { function, .. } if function == function_id)))));

    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for module in [module, loaded] {
        let implementation = module
            .trait_implementations("IntoIterator")
            .find(|implementation| implementation.target() == "Counter")
            .expect("blanket method must be reachable through the ordinary trait table");
        assert!(implementation.methods().any(|method| method == "into_iter"));
        assert_eq!(
            module.execute_value().unwrap().get_cloned::<bool>(),
            Ok(true)
        );
    }
}

#[test]
fn blanket_preserves_ownership_provenance_and_exact_trait_identity() {
    let mut accepted = Vec::new();
    for (name, source) in [
        (
            "moved receiver",
            include_str!("fixtures/builtin_impls/moved.rils"),
        ),
        (
            "borrowed local escape",
            include_str!("fixtures/builtin_impls/borrow_escape.rils"),
        ),
        (
            "unrelated same-name bound",
            include_str!("fixtures/builtin_impls/shadow_bound.rils"),
        ),
        (
            "reverse declaration overlap",
            include_str!("fixtures/builtin_impls/overlap_reverse.rils"),
        ),
    ] {
        if rils_runtime::eval_value(source).is_ok() {
            accepted.push(format!("{name}: interpreter accepted"));
        }
        if compile(source).is_ok() {
            accepted.push(format!("{name}: compiler accepted"));
        }
    }
    assert!(accepted.is_empty(), "{}", accepted.join("\n"));
}
