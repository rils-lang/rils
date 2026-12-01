use rils_bytecode::{BytecodeModule, compile};

#[test]
fn native_associated_function_values_match_all_backends() {
    for source in [
        include_str!("fixtures/native_function_values/receivers.rils"),
        include_str!("fixtures/native_function_values/aliases.rils"),
        include_str!("fixtures/native_function_values/callbacks.rils"),
        include_str!("fixtures/native_function_values/generic.rils"),
        include_str!("fixtures/native_function_values/projections.rils"),
        include_str!("fixtures/native_function_values/callback_method.rils"),
        include_str!("fixtures/native_function_values/identity.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter: {error}\n{source}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler: {error}\n{source}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
        }
    }
}

#[test]
fn native_function_values_preserve_declared_constraints_and_failures() {
    for (source, expected) in [
        (
            include_str!("fixtures/native_function_values/invalid_bound.rils"),
            "required trait",
        ),
        (
            include_str!("fixtures/native_function_values/invalid_signature.rils"),
            "expect",
        ),
    ] {
        let error = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}\n{source}");
        let error = compile(source)
            .err()
            .expect("invalid native function value");
        assert!(error.message.contains(expected), "{error}\n{source}");
    }
    let source = include_str!("fixtures/native_function_values/failure.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for error in [
        interpreted,
        compiled.execute_value().unwrap_err().to_string(),
        loaded.execute_value().unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("unwrap") && error.contains("None"),
            "{error}"
        );
    }
}

#[test]
fn unresolved_native_function_values_report_the_signature_at_the_path() {
    let source = include_str!("fixtures/native_function_values/unresolved.rils");
    let error = compile(source)
        .err()
        .expect("unresolved generic native function value");
    assert!(
        error.message.contains("native function value signature"),
        "{error}"
    );
    assert_eq!(&source[error.span.start..error.span.end], "Vec::new");
}
