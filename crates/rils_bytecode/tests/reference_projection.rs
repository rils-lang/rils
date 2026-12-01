use rils_bytecode::{BytecodeModule, compile};

#[test]
fn explicit_dereference_uses_only_its_outer_permission() {
    let source = include_str!("fixtures/native_records/one_dereference.rils");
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

    let invalid = include_str!("fixtures/native_records/one_dereference_invalid.rils");
    let error = compile(invalid)
        .err()
        .expect("shared extraction must be rejected");
    assert!(
        error.message.contains("cannot extract a mutable reference"),
        "{error:?}"
    );
    let error = rils_runtime::eval_value(invalid).expect_err("interpreter must reject extraction");
    assert!(error.to_string().contains("mutable reference"), "{error:?}");
}

#[test]
fn immutable_tuple_preserves_mutable_reference_field() {
    for source in [
        include_str!("fixtures/native_records/tuple_mutable_reference_projection.rils"),
        include_str!("fixtures/native_records/nested_tuple_mutable_reference_projection.rils"),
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
fn shared_reference_field_cannot_be_mutably_borrowed() {
    for source in [
        include_str!("fixtures/native_records/tuple_shared_reference_projection.rils"),
        include_str!("fixtures/native_records/shared_tuple_reference_projection.rils"),
        include_str!("fixtures/native_records/nested_tuple_shared_reference_projection.rils"),
    ] {
        assert!(rils_runtime::eval_value(source).is_err());
        let error = compile(source)
            .err()
            .expect("compilation must fail")
            .to_string();
        assert!(error.contains("cannot mutably reference"), "{error}");
    }
}

#[test]
fn immutable_tuple_owned_field_cannot_be_assigned() {
    let source = include_str!("fixtures/native_records/immutable_tuple_owned_projection.rils");
    assert!(rils_runtime::eval_value(source).is_err());
    let error = compile(source)
        .err()
        .expect("compilation must fail")
        .to_string();
    assert!(error.contains("cannot assign"), "{error}");
}

#[test]
fn mutable_reference_cannot_be_extracted_through_a_shared_container() {
    for (name, source) in [
        (
            "tuple",
            include_str!("fixtures/native_records/shared_extract_tuple.rils"),
        ),
        (
            "unused tuple field",
            include_str!("fixtures/native_records/shared_extract_without_write.rils"),
        ),
        (
            "nested tuple",
            include_str!("fixtures/native_records/shared_extract_nested_tuple.rils"),
        ),
        (
            "nested aggregate",
            include_str!("fixtures/native_records/shared_extract_nested_aggregate.rils"),
        ),
        (
            "array",
            include_str!("fixtures/native_records/shared_extract_array.rils"),
        ),
        (
            "generic struct",
            include_str!("fixtures/native_records/shared_extract_generic_struct.rils"),
        ),
        (
            "tuple parameter",
            include_str!("fixtures/native_records/shared_extract_tuple_parameter.rils"),
        ),
    ] {
        let error = rils_runtime::eval_value(source)
            .err()
            .unwrap_or_else(|| panic!("interpreter accepted {name}"))
            .to_string();
        assert!(
            error.contains("shared") && error.contains("mutable"),
            "{name}: {error}"
        );

        let error = compile(source)
            .err()
            .unwrap_or_else(|| panic!("compiler accepted {name}"))
            .to_string();
        assert!(
            error.contains("shared") && error.contains("mutable"),
            "{name}: {error}"
        );
    }
}

#[test]
fn mutable_reference_fields_allow_shared_reads_and_multiple_mutable_aliases() {
    for source in [
        include_str!("fixtures/native_records/shared_read_mutable_reference.rils"),
        include_str!("fixtures/native_records/owned_tuple_multiple_mutable_references.rils"),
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
