use rils_bytecode::{BytecodeModule, compile};

#[test]
fn enum_pattern_identities_match_in_both_backends_and_after_loading() {
    for (name, source) in [
        (
            "structured",
            include_str!("fixtures/enum_pattern_identities/structured.rils"),
        ),
        (
            "unit",
            include_str!("fixtures/enum_pattern_identities/unit.rils"),
        ),
        (
            "native",
            include_str!("fixtures/enum_pattern_identities/native.rils"),
        ),
        (
            "shadow",
            include_str!("fixtures/enum_pattern_identities/shadow.rils"),
        ),
        (
            "positional",
            include_str!("fixtures/enum_pattern_identities/positional.rils"),
        ),
        (
            "ownership",
            include_str!("fixtures/enum_pattern_identities/ownership.rils"),
        ),
    ] {
        let compiled = compile(source).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{name}: {error:?}")),
            compiled
                .execute_value()
                .unwrap_or_else(|error| panic!("{name}: {error:?}")),
            BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap())
                .unwrap()
                .execute_value()
                .unwrap_or_else(|error| panic!("{name}: {error:?}")),
            loaded
                .execute_value()
                .unwrap_or_else(|error| panic!("{name}: {error:?}")),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name}");
        }
    }
}

#[test]
fn enum_pattern_identities_cross_file_reexports() {
    for project in ["project", "indexed"] {
        let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/enum_pattern_identities")
            .join(project)
            .join("main.rils");
        let compiled = rils_bytecode::compile_file(&entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::Engine::new().eval_file_value(&entry).unwrap(),
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
            BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap())
                .unwrap()
                .execute_value()
                .unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn nominal_patterns_check_slots_of_values_from_another_image() {
    let consumers = compile(include_str!("fixtures/enum_pattern_identities/slots.rils")).unwrap();
    let compatible = BytecodeModule::from_bytes(&consumers.to_stripped_bytes().unwrap()).unwrap();
    let incompatible = compile(include_str!(
        "fixtures/enum_pattern_identities/incompatible_slots.rils"
    ))
    .unwrap();
    for (make, read) in [
        ("make_point", "read_point"),
        ("make_point", "read_referenced_point"),
        ("make_event", "read_event"),
        ("make_unit", "read_unit"),
        ("make_tuple", "read_tuple"),
    ] {
        let value = compatible.call_value(make, vec![]).unwrap();
        assert_eq!(
            consumers
                .call_value(read, vec![value])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(42)
        );
        let value = incompatible.call_value(make, vec![]).unwrap();
        let error = consumers.call_value(read, vec![value]).unwrap_err();
        assert!(error.message.contains("supplying image"), "{error}");
    }
}

#[test]
fn rejected_redeclarations_preserve_record_pattern_slots_in_a_live_engine() {
    let mut engine = rils_runtime::Engine::new();
    engine
        .eval_value(include_str!("fixtures/enum_pattern_identities/slots.rils"))
        .unwrap();
    let error = engine
        .eval_value(include_str!(
            "fixtures/enum_pattern_identities/incompatible_slots.rils"
        ))
        .unwrap_err();
    assert!(error.to_string().contains("already defined"), "{error}");
    for source in [
        "read_point(make_point())",
        "read_referenced_point(make_point())",
        "match make_point() { Point { y, x: _ } => y }",
        "read_event(make_event())",
    ] {
        assert_eq!(
            engine.eval_value(source).unwrap().get_cloned::<i32>(),
            Ok(42),
            "{source}"
        );
    }
}

#[test]
fn enum_pattern_identities_use_host_slots_independently_of_raw_discriminants() {
    use rils_bytecode::{BytecodeHost, HostContract, compile_with_host};
    use rils_runtime::{Engine, FunctionSignature, IntegerType, Type, host_enum_value};
    let source = include_str!("fixtures/enum_pattern_identities/host.rils");
    let mut contract = HostContract::new();
    contract
        .register_enum_type(
            "host::Status",
            IntegerType::U32,
            true,
            [("Waiting".into(), 1), ("Ready".into(), 128)],
        )
        .unwrap();
    let result = Type::named("host::Status");
    let signature = FunctionSignature::fixed(vec![], result.clone());
    contract
        .register_function(1, "host::sample", signature.clone(), "host")
        .unwrap();
    let definition = contract
        .host_type("host::Status")
        .unwrap()
        .enum_definition
        .clone()
        .unwrap();
    let compiled = compile_with_host(source, &contract).unwrap();
    let full = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap();
    let mut different = definition.clone();
    *different.variants.get_mut("Ready").unwrap() = 64;
    for (schema, raw, expected) in [
        (&definition, 128, Some(1)),
        (&definition, 1, Some(2)),
        (&definition, 129, Some(3)),
        (&different, 64, None),
    ] {
        let mut engine = Engine::new();
        engine.register_host_contract_types(&contract).unwrap();
        let input = schema.clone();
        engine
            .register_module_typed_function("host", "sample", vec![], result.clone(), move |_| {
                host_enum_value("host::Status", &input, raw)
            })
            .unwrap();
        let mut host = BytecodeHost::standard();
        host.allow_capability("host");
        host.register_host_contract(&contract).unwrap();
        let input = schema.clone();
        host.register_function("host::sample", signature.clone(), "host", move |_| {
            host_enum_value("host::Status", &input, raw)
        })
        .unwrap();
        let results = std::iter::once(engine.eval_value(source).map_err(|error| error.to_string()))
            .chain([&compiled, &full, &stripped].map(|image| {
                image
                    .execute_value_with_host(&host)
                    .map_err(|error| error.to_string())
            }));
        for result in results {
            if let Some(expected) = expected {
                assert_eq!(result.unwrap().get_cloned::<i32>(), Ok(expected));
            } else {
                let error = result.unwrap_err();
                assert!(
                    error.contains("contract") || error.contains("supplying image"),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn enum_pattern_identities_check_host_owners_and_unnamed_flags_combinations() {
    use rils_bytecode::{HostContract, compile_with_host};
    use rils_runtime::IntegerType;
    let mut host = HostContract::new();
    for name in ["host::Status", "host::Other"] {
        host.register_enum_type(
            name,
            IntegerType::U32,
            true,
            [("Ready".into(), 128), ("Waiting".into(), 1)],
        )
        .unwrap();
    }
    for (source, message) in [
        (
            include_str!("fixtures/enum_pattern_identities/host_missing_fallback.rils"),
            "missing _",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/host_wrong_owner.rils"),
            "does not belong",
        ),
    ] {
        let errors = rils_frontend::analyze_with_host(source, &host)
            .unwrap()
            .diagnostics;
        assert!(
            errors.iter().any(|error| error.message.contains(message)),
            "{message}: {errors:?}"
        );
        assert!(compile_with_host(source, &host).is_err());
    }
}
