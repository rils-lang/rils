use rils_bytecode::{BytecodeModule, compile};
use rils_execution::{RilsValue, Type, Value};
use rils_runtime::eval_value;

#[test]
fn stripped_records_keep_evaluation_order_exports_and_derived_debug() {
    use std::{cell::RefCell, path::Path, rc::Rc};
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native_records/indexed_symbols.rils");
    let module = rils_bytecode::compile_file(&path).unwrap();
    let full = module.to_bytes().unwrap();
    let stripped = module.to_stripped_bytes().unwrap();
    assert!(stripped.len() < full.len());
    assert!(
        stripped
            .windows(b"read_bound_marker".len())
            .any(|text| text == b"read_bound_marker")
    );
    for symbol in ["advance_private_counter", "indexed_symbols.rils"] {
        assert!(
            full.windows(symbol.len())
                .any(|text| text == symbol.as_bytes())
        );
        assert!(
            !stripped
                .windows(symbol.len())
                .any(|text| text == symbol.as_bytes())
        );
    }
    let output = Rc::new(RefCell::new(Vec::new()));
    let mut engine = rils_runtime::Engine::new();
    let captured = output.clone();
    engine.set_output_handler(move |text, _| {
        captured.borrow_mut().push(text.to_owned());
        Ok(())
    });
    assert_eq!(
        engine.eval_file(&path).unwrap().get_cloned::<i32>(),
        Ok(121)
    );
    let expected = output.take();
    assert_eq!(expected.len(), 1);
    assert!(
        expected[0].contains("left: 12") && expected[0].contains("right: 1"),
        "{expected:?}"
    );
    let mut host = rils_bytecode::BytecodeHost::standard();
    let captured = output.clone();
    host.set_output_handler(move |text, _| {
        captured.borrow_mut().push(text.to_owned());
        Ok(())
    })
    .unwrap();
    for bytes in [&full, &stripped] {
        let loaded = BytecodeModule::from_bytes(bytes).unwrap();
        assert!(
            loaded
                .validate_host(&rils_bytecode::BytecodeHost::standard())
                .is_err()
        );
        assert_eq!(
            loaded
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(121)
        );
        assert_eq!(output.take(), expected);
        assert_eq!(
            loaded
                .call_value_with_host_and_limits("example", vec![], &host, Default::default())
                .unwrap()
                .get_cloned::<i32>(),
            Ok(121)
        );
        assert_eq!(output.take(), expected);
    }
}

fn run_all(source: &str) -> [Value; 4] {
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    [
        eval_value(source).unwrap(),
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
        BytecodeModule::from_bytes(&module.to_stripped_bytes().unwrap())
            .unwrap()
            .execute_value()
            .unwrap(),
    ]
}

#[test]
fn resolved_fields_keep_module_identity_and_instance_specific_offsets() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native_records/field_owners/main.rils");
    let module = rils_bytecode::compile_file(&path).unwrap();
    assert_eq!(
        rils_runtime::Engine::new()
            .eval_file(&path)
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    for value in [
        module.execute_value().unwrap(),
        BytecodeModule::from_bytes(&module.to_bytes().unwrap())
            .unwrap()
            .execute_value()
            .unwrap(),
        BytecodeModule::from_bytes(&module.to_stripped_bytes().unwrap())
            .unwrap()
            .execute_value()
            .unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }
}

#[test]
fn standalone_and_generic_records_retain_native_storage() {
    for (source, name) in [
        (include_str!("fixtures/native_records/stored.rils"), "Item"),
        (
            include_str!("fixtures/native_records/generic.rils"),
            "Holder<i32>",
        ),
        (
            include_str!("fixtures/native_records/returned.rils"),
            "Item",
        ),
        (include_str!("fixtures/native_records/empty.rils"), "Empty"),
        (
            include_str!("fixtures/native_records/phantom.rils"),
            "Phantom<string>",
        ),
    ] {
        for (backend, value) in run_all(source).into_iter().enumerate() {
            let Value::Dynamic(ref object) = value else {
                panic!("backend {backend}: retained legacy record: {value:?}");
            };
            assert!(!object.is_inline(), "references require a stable owner");
            assert_eq!(Type::of_value(&value).unwrap().to_string(), name);
            assert!(!value.is_copy(), "fields do not implicitly implement Copy");
        }
    }
    for value in run_all(include_str!("fixtures/native_records/stored.rils")) {
        let host = RilsValue::new(value);
        assert_eq!(host.field(0).unwrap().get_cloned::<i32>().unwrap(), 42);
        assert_eq!(
            host.field(1).unwrap().get_cloned::<String>().unwrap(),
            "owned"
        );
    }
}

#[test]
fn record_ownership_methods_and_patterns_agree_across_backends() {
    for (name, source, expected) in [
        (
            "partial move",
            include_str!("fixtures/native_records/partial.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "receivers",
            include_str!("fixtures/native_records/receivers.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "nested owned receiver",
            include_str!("fixtures/native_records/nested_receiver.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "owned receiver returns native composition",
            include_str!("fixtures/native_records/owned_return.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "owned pattern",
            include_str!("fixtures/native_records/owned_pattern.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "borrowed pattern",
            include_str!("fixtures/native_records/borrowed_pattern.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "Copy owners",
            include_str!("fixtures/native_records/copy.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "native collection receivers",
            include_str!("fixtures/native_records/collections.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "iterator scope cleanup",
            include_str!("fixtures/native_records/loop_cleanup.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "Clone owners",
            include_str!("fixtures/native_records/clone.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
        (
            "nested context types",
            include_str!("fixtures/native_records/contextual.rils"),
            Value::from(rils_execution::value::native_i32(42)),
        ),
    ] {
        for value in run_all(source) {
            assert_eq!(value, expected, "{name}: {source}");
        }
    }
}

#[test]
fn generic_constructors_keep_call_and_lexical_types_after_arguments_are_moved() {
    for (source, expected) in [
        (
            include_str!("fixtures/native_records/generic_closure.rils"),
            "Choice<string>",
        ),
        (
            include_str!("fixtures/native_records/generic_method.rils"),
            "Choice<string>",
        ),
    ] {
        for value in run_all(source) {
            assert!(matches!(value, Value::Dynamic(_)));
            assert_eq!(Type::of_value(&value).unwrap().to_string(), expected);
            assert!(!value.is_copy());
        }
    }
}

#[test]
fn unresolved_phantom_arguments_cannot_create_instances() {
    let source = include_str!("fixtures/native_records/unresolved.rils");
    assert!(compile(source).is_err());
    assert!(eval_value(source).is_err());
}

#[test]
fn missing_field_on_a_known_record_is_a_source_error() {
    let source = include_str!("fixtures/native_records/missing_field.rils");
    let error = compile(source).err().expect("invalid field compiled");
    let interpreted = eval_value(source).unwrap_err();
    assert_eq!(&source[error.span.start..error.span.end], "missing");
    assert_eq!(error.span, interpreted.span());
    assert!(error.message.contains("missing"), "{error}");
}

#[test]
fn standard_io_errors_and_their_kinds_are_native_instances() {
    let source = include_str!("fixtures/native_records/io_error.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = rils_bytecode::BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    for value in [
        eval_value(source).unwrap(),
        module.execute_value_with_host(&host).unwrap(),
        loaded.execute_value_with_host(&host).unwrap(),
    ] {
        assert!(matches!(value, Value::Dynamic(_)));
        assert_eq!(Type::of_value(&value), Some(Type::named("std::io::Error")));
        let kind = rils_execution::value::native_instance::borrow_field(&value, "kind").unwrap();
        let active = rils_execution::value::native_instance::enum_variant(&kind)
            .unwrap()
            .unwrap();
        assert_eq!(active.name(), "NotFound");
        assert!(
            !RilsValue::new(value)
                .field(1)
                .unwrap()
                .get_cloned::<String>()
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn native_collection_receivers_retain_element_leases() {
    let source = include_str!("fixtures/native_records/referenced_collection.rils");
    let interp_err = eval_value(source).unwrap_err().to_string();
    assert!(
        interp_err.contains("referenced") || interp_err.contains("borrow"),
        "{interp_err}"
    );
    match compile(source) {
        Err(error) => {
            let msg = error.to_string();
            assert!(
                msg.contains("referenced") || msg.contains("borrow"),
                "{msg}"
            );
        }
        Ok(module) => {
            let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
            for error in [
                module.execute_value().unwrap_err().to_string(),
                loaded.execute_value().unwrap_err().to_string(),
            ] {
                assert!(
                    error.contains("referenced") || error.contains("borrow"),
                    "{error}"
                );
            }
        }
    }
}
