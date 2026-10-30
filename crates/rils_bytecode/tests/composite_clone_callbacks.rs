use rils_bytecode::{BytecodeModule, compile};

#[test]
fn composite_clone_dispatches_active_children_through_their_trait() {
    for (name, source) in [
        (
            "option",
            include_str!("fixtures/composite_clone_callbacks/option.rils"),
        ),
        (
            "result",
            include_str!("fixtures/composite_clone_callbacks/result.rils"),
        ),
        (
            "tuple and array",
            include_str!("fixtures/composite_clone_callbacks/aggregates.rils"),
        ),
        (
            "generic",
            include_str!("fixtures/composite_clone_callbacks/generic.rils"),
        ),
        (
            "trait method value",
            include_str!("fixtures/composite_clone_callbacks/function_value.rils"),
        ),
        (
            "deque",
            include_str!("fixtures/composite_clone_callbacks/deque.rils"),
        ),
        (
            "deque method value",
            include_str!("fixtures/composite_clone_callbacks/deque_function_value.rils"),
        ),
        (
            "reference levels",
            include_str!("fixtures/composite_clone_callbacks/references.rils"),
        ),
        (
            "structural clone and trait clone",
            include_str!("fixtures/composite_clone_callbacks/structural_clone.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
        let module =
            compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for (backend, value) in [
            ("interpreter", interpreted),
            (
                "VM",
                module
                    .execute_value()
                    .unwrap_or_else(|error| panic!("VM rejected {name}: {error}")),
            ),
            (
                "loaded VM",
                loaded
                    .execute_value()
                    .unwrap_or_else(|error| panic!("loaded VM rejected {name}: {error}")),
            ),
        ] {
            assert_eq!(value.get_cloned::<i32>(), Ok(42), "{name}, {backend}");
        }
    }
}
