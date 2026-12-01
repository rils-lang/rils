use rils_bytecode::{BytecodeModule, compile};

#[test]
fn native_trait_method_syntax_matches_qualified_dispatch() {
    let source = include_str!("fixtures/hash_contracts/method_syntax.rils");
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
fn structural_trait_methods_preserve_borrows_and_generic_dispatch() {
    let source = include_str!("fixtures/hash_contracts/method_structural.rils");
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
fn native_method_keeps_standard_trait_identity_when_shadowed() {
    let source = include_str!("fixtures/hash_contracts/method_trait_identity.rils");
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
fn native_trait_method_specializes_user_hashers() {
    let source = include_str!("fixtures/hash_contracts/method_user_hasher.rils");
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
fn hasher_trait_calls_user_state_in_every_backend() {
    let source = include_str!("fixtures/hash_contracts/hasher_trait.rils");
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
fn standard_hasher_uses_the_same_rust_state_in_every_backend() {
    use std::hash::Hasher;
    let mut expected = std::collections::hash_map::DefaultHasher::new();
    expected.write(&[1, 2, 3]);
    let source = include_str!("fixtures/hash_contracts/default_hasher.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(
            value.get_cloned::<u64>(),
            Ok(expected.finish()),
            "{backend}"
        );
    }
}

#[test]
fn derived_hash_uses_the_field_implementation_in_every_backend() {
    use std::hash::Hasher;
    let mut expected = std::collections::hash_map::DefaultHasher::new();
    expected.write(&[7]);
    let source = include_str!("fixtures/hash_contracts/custom_hash.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<u64>(), Ok(expected.finish()));
    }
}

#[test]
fn primitive_hash_uses_its_standard_library_registration() {
    use std::hash::{Hash, Hasher};
    let mut expected = std::collections::hash_map::DefaultHasher::new();
    7i32.hash(&mut expected);
    let source = include_str!("fixtures/hash_contracts/primitive_hash.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<u64>(), Ok(expected.finish()));
    }
}

#[test]
fn native_fields_feed_user_supplied_hasher() {
    let source = include_str!("fixtures/hash_contracts/user_hasher.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<u64>(), Ok(7));
    }
}

#[test]
fn native_option_dispatches_its_element_hash() {
    use std::hash::{Hash, Hasher};
    let mut expected = std::collections::hash_map::DefaultHasher::new();
    1usize.hash(&mut expected);
    expected.write(&[2]);
    let source = include_str!("fixtures/hash_contracts/nested_hash.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("vm", compiled.execute_value().unwrap()),
        ("loaded", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(
            value.get_cloned::<u64>(),
            Ok(expected.finish()),
            "{backend}"
        );
    }
}

#[test]
fn native_callback_selects_the_concrete_generic_method_instance() {
    let source = include_str!("fixtures/hash_contracts/callback_instances.rils");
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
fn native_callback_specializes_both_owner_and_method_parameters() {
    let source = include_str!("fixtures/hash_contracts/generic_callback_owner.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<u64>(), Ok(8));
    }
}

#[test]
fn declared_primitive_hashes_cover_all_integer_widths_and_common_leaves() {
    fn digest<T: std::hash::Hash>(value: &T) -> u64 {
        use std::hash::Hasher;
        let mut state = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut state);
        state.finish()
    }
    let expected = vec![
        digest(&-12i8),
        digest(&-123i16),
        digest(&-1234i32),
        digest(&-12345i64),
        digest(&-123456i128),
        digest(&-17isize),
        digest(&12u8),
        digest(&123u16),
        digest(&1234u32),
        digest(&12345u64),
        digest(&123456u128),
        digest(&17usize),
        digest(&true),
        digest(&'中'),
        digest(&String::from("hello")),
        digest(&()),
    ];
    let source = include_str!("fixtures/hash_contracts/primitive_matrix.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        let actual = value
            .with_native_view(|view| {
                (0..expected.len())
                    .map(|index| view.field(index)?.with_rust::<u64, _>(|value| *value))
                    .collect::<Result<Vec<_>, String>>()
            })
            .unwrap()
            .unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
fn hashing_propagates_user_hasher_failures() {
    let source = include_str!("fixtures/hash_contracts/hasher_error.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        interpreted,
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("bounds") || error.contains("index"),
            "{error}"
        );
    }
}
