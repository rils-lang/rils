use rils_bytecode::{BytecodeModule, compile};

#[test]
fn for_next_uses_the_standard_trait_in_every_backend() {
    let mut failures = Vec::new();
    for (name, source) in [
        (
            "module-local Iterator name",
            include_str!("fixtures/iterator_dispatch/module.rils"),
        ),
        (
            "enum iterator",
            include_str!("fixtures/iterator_dispatch/enum.rils"),
        ),
        (
            "inherent next",
            include_str!("fixtures/iterator_dispatch/inherent.rils"),
        ),
        (
            "unrelated and shadowed traits",
            include_str!("fixtures/iterator_dispatch/traits.rils"),
        ),
        (
            "generic iterator",
            include_str!("fixtures/iterator_dispatch/generic.rils"),
        ),
        (
            "borrowed cursors and loop control",
            include_str!("fixtures/iterator_dispatch/borrowed.rils"),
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
                record(
                    "loaded VM",
                    module
                        .to_bytes()
                        .and_then(|bytes| BytecodeModule::from_bytes(&bytes))
                        .map_err(|error| error.to_string())
                        .and_then(|module| {
                            module.execute_value().map_err(|error| error.to_string())
                        }),
                );
            }
            Err(error) => record("compile", Err(error.to_string())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn for_binding_does_not_relax_explicit_ambiguity_or_reference_escape() {
    for source in [
        include_str!("fixtures/iterator_dispatch/ambiguous.rils"),
        include_str!("fixtures/iterator_dispatch/escape.rils"),
    ] {
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter: {source}"
        );
        assert!(compile(source).is_err(), "compiler: {source}");
    }
}
