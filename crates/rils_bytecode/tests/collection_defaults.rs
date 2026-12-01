use rils_bytecode::{BytecodeModule, compile};

fn assert_backends(name: &str, source: &str) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{name}, interpreter: {error}"));
    assert_eq!(
        interpreted.get_cloned::<i32>(),
        Ok(42),
        "{name}, interpreter"
    );

    let module = compile(source).unwrap_or_else(|error| panic!("{name}, compile: {error}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for (backend, module) in [("VM", module), ("loaded VM", loaded)] {
        let value = module
            .execute_value()
            .unwrap_or_else(|error| panic!("{name}, {backend}: {error}"));
        assert_eq!(value.get_cloned::<i32>(), Ok(42), "{name}, {backend}");
    }
}

#[test]
fn all_collection_defaults_construct_usable_native_storage() {
    assert_backends(
        "trait paths",
        include_str!("fixtures/collection_defaults/trait_paths.rils"),
    );
}

#[test]
fn collection_defaults_preserve_type_and_trait_aliases() {
    assert_backends(
        "aliases",
        include_str!("fixtures/collection_defaults/aliases.rils"),
    );
}

#[test]
fn nested_tuple_and_array_defaults_create_independent_collections() {
    assert_backends(
        "nested",
        include_str!("fixtures/collection_defaults/nested.rils"),
    );
}

#[test]
fn derived_defaults_call_user_implementations_and_native_collection_methods() {
    assert_backends(
        "derived",
        include_str!("fixtures/collection_defaults/derived.rils"),
    );
}

#[test]
fn defaults_resolve_custom_types_in_nested_module_fields() {
    assert_backends(
        "module fields",
        include_str!("fixtures/collection_defaults/module_fields.rils"),
    );
}

#[test]
fn empty_collection_defaults_do_not_require_element_defaults() {
    assert_backends(
        "no element bound",
        include_str!("fixtures/collection_defaults/no_element_bound.rils"),
    );
}

#[test]
fn user_collection_names_keep_their_own_default_implementations() {
    assert_backends(
        "shadowed",
        include_str!("fixtures/collection_defaults/shadowed.rils"),
    );
}

#[test]
fn a_root_user_vec_does_not_reach_native_default_storage() {
    let source = include_str!("fixtures/collection_defaults/no_vec_default.rils");
    let error = rils_runtime::eval_value(source).unwrap_err().to_string();
    assert!(
        error.contains("Vec") && error.contains("Default"),
        "{error}"
    );
}

#[test]
fn user_collection_names_and_fields_still_require_default_implementations() {
    for (name, source) in [
        (
            "model::Vec",
            include_str!("fixtures/collection_defaults/no_module_vec_default.rils"),
        ),
        (
            "VecDeque",
            include_str!("fixtures/collection_defaults/no_deque_default.rils"),
        ),
        (
            "BinaryHeap",
            include_str!("fixtures/collection_defaults/no_heap_default.rils"),
        ),
        (
            "HashMap",
            include_str!("fixtures/collection_defaults/no_hash_map_default.rils"),
        ),
        (
            "BTreeMap",
            include_str!("fixtures/collection_defaults/no_tree_map_default.rils"),
        ),
        (
            "HashSet",
            include_str!("fixtures/collection_defaults/no_hash_set_default.rils"),
        ),
        (
            "BTreeSet",
            include_str!("fixtures/collection_defaults/no_tree_set_default.rils"),
        ),
        (
            "derived field",
            include_str!("fixtures/collection_defaults/missing_field_default.rils"),
        ),
    ] {
        let runtime_error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(runtime_error.contains("Default"), "{name}: {runtime_error}");
        let compile_error = compile(source)
            .err()
            .unwrap_or_else(|| panic!("{name}: missing Default implementation compiled"))
            .to_string();
        assert!(compile_error.contains("Default"), "{name}: {compile_error}");
    }
}
