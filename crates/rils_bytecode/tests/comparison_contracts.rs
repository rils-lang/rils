use rils_bytecode::{BytecodeModule, compile};

#[test]
fn user_total_order_runs_in_interpreter_vm_and_loaded_bytecode() {
    let source = include_str!("fixtures/comparison_contracts/direct.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn primitive_total_order_runs_in_interpreter_vm_and_loaded_bytecode() {
    let source = include_str!("fixtures/comparison_contracts/primitive.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn primitive_partial_order_runs_in_interpreter_vm_and_loaded_bytecode() {
    for source in [
        include_str!("fixtures/comparison_contracts/partial_primitive.rils"),
        include_str!("fixtures/comparison_contracts/nan.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn ordered_set_uses_the_user_defined_order() {
    let source = include_str!("fixtures/comparison_contracts/ordered_collection.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn ordered_map_uses_the_user_defined_order_for_queries_and_replacement() {
    let source = include_str!("fixtures/comparison_contracts/ordered_map.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn ordered_set_algebra_uses_the_user_defined_order() {
    let source = include_str!("fixtures/comparison_contracts/ordered_set_algebra.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn heap_uses_the_user_defined_order() {
    let source = include_str!("fixtures/comparison_contracts/ordered_heap.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn ordered_cloned_results_use_the_user_clone_implementation() {
    let source = include_str!("fixtures/comparison_contracts/ordered_clone.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn ordering_operators_use_partial_ord_without_moving_values() {
    let source = include_str!("fixtures/comparison_contracts/operators.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn ordering_operator_propagates_user_comparison_failure() {
    let source = include_str!("fixtures/comparison_contracts/operator_error.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        interpreted,
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(error.contains("zero"), "{error}");
    }
}

#[test]
fn ordering_operators_honor_overridden_trait_methods() {
    let source = include_str!("fixtures/comparison_contracts/partial_ord_overrides.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn add_uses_trait_arguments_and_associated_output() {
    let source = include_str!("fixtures/comparison_contracts/add_operator.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn equality_operators_honor_trait_overrides_without_moving_values() {
    let source = include_str!("fixtures/comparison_contracts/partial_eq_overrides.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn equality_supports_distinct_rhs_and_default_ne() {
    let source = include_str!("fixtures/comparison_contracts/partial_eq_generic.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn add_dispatches_generic_implementations() {
    let source = include_str!("fixtures/comparison_contracts/add_generic_impl.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn equality_dispatches_generic_implementations() {
    let source = include_str!("fixtures/comparison_contracts/partial_eq_generic_impl.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn nested_comparisons_call_the_element_partial_eq() {
    let source = include_str!("fixtures/comparison_contracts/nested_partial_eq.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (name, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
    }
}

#[test]
fn derived_partial_eq_dispatches_struct_and_enum_fields() {
    let source = include_str!("fixtures/comparison_contracts/derived_partial_eq.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (name, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
    }
}

#[test]
fn multiple_derived_traits_preserve_distinct_methods() {
    let source = include_str!("fixtures/comparison_contracts/combined_derive.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn generic_nested_equality_uses_element_bound() {
    let source = include_str!("fixtures/comparison_contracts/generic_nested_partial_eq.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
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
fn module_derived_equality_calls_module_trait_implementations() {
    let source = include_str!("fixtures/comparison_contracts/module_partial_eq.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (name, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
    }
}

#[test]
fn standard_equality_keeps_its_identity_when_a_local_trait_has_the_same_name() {
    let source = include_str!("fixtures/comparison_contracts/shadowed_partial_eq.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (name, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
    }
}

#[test]
fn equality_contracts_reject_undeclared_or_invalid_implementations() {
    for (source, expected) in [
        (
            include_str!("fixtures/comparison_contracts/missing_partial_eq.rils"),
            "PartialEq",
        ),
        (
            include_str!("fixtures/comparison_contracts/missing_vector_partial_eq.rils"),
            "PartialEq",
        ),
        (
            include_str!("fixtures/comparison_contracts/derived_missing_partial_eq.rils"),
            // The expanded body can report the missing field trait before the derive checker.
            "PartialEq",
        ),
        (
            include_str!("fixtures/comparison_contracts/missing_eq_supertrait.rils"),
            "supertrait",
        ),
    ] {
        let compile_error = compile(source)
            .err()
            .unwrap_or_else(|| panic!("must reject: {source}"));
        assert!(
            compile_error.to_string().contains(expected),
            "{compile_error}"
        );
        let runtime_error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(runtime_error.contains(expected), "{runtime_error}");
    }
}
