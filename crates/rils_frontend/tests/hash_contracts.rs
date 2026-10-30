use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn hash_method_contracts_use_declarations_and_trait_identity() {
    for (source, expected) in [
        (include_str!("fixtures/hash_contracts/valid.rils"), None),
        (
            include_str!("fixtures/hash_contracts/float_insert.rils"),
            Some("Eq"),
        ),
        (
            include_str!("fixtures/hash_contracts/missing_bound.rils"),
            Some("Hash"),
        ),
        (
            include_str!("fixtures/hash_contracts/missing_eq.rils"),
            Some("Eq"),
        ),
        (
            include_str!("fixtures/hash_contracts/missing_hash.rils"),
            Some("Hash"),
        ),
        (
            include_str!("fixtures/hash_contracts/qualified_query.rils"),
            Some("Eq"),
        ),
        (
            include_str!("fixtures/hash_contracts/bound_method.rils"),
            Some("Eq"),
        ),
        (
            include_str!("fixtures/hash_contracts/trait_identity.rils"),
            Some("Hash"),
        ),
        (
            include_str!("fixtures/hash_contracts/non_clone_value.rils"),
            Some("Clone"),
        ),
        (
            include_str!("fixtures/hash_contracts/non_clone_set.rils"),
            Some("Clone"),
        ),
        (
            include_str!("fixtures/hash_contracts/inactive_key.rils"),
            Some("Eq"),
        ),
        (
            include_str!("fixtures/hash_contracts/generic_derive_invalid.rils"),
            Some("Eq"),
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let result = analyze_program(&program);
        if let Some(required) = expected {
            assert!(
                result.diagnostics.iter().any(|error| error
                    .message
                    .contains(&format!("required trait `{required}`"))),
                "{source}\n{:?}",
                result.diagnostics
            );
        } else {
            assert!(
                result.diagnostics.is_empty(),
                "{source}\n{:?}",
                result.diagnostics
            );
        }
    }
}

#[test]
fn generic_derive_still_checks_concrete_fields() {
    let source = include_str!("fixtures/hash_contracts/generic_derive_bad_field.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let result = analyze_program(&program);
    for required in ["Eq", "Hash"] {
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("field type `f64`")
                    && diagnostic.message.contains(required)),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn structural_hash_method_requires_hash_for_its_fields() {
    for (source, expected) in [
        (
            include_str!("fixtures/hash_contracts/method_missing_hash.rils"),
            1,
        ),
        (
            include_str!("fixtures/hash_contracts/method_missing_hash_structural.rils"),
            2,
        ),
    ] {
        let result = analyze_program(&parse(lex(source).unwrap()).unwrap());
        let errors = result
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic
                    .message
                    .contains("required trait for method `hash`")
            })
            .count();
        assert_eq!(errors, expected, "{:?}", result.diagnostics);
    }
}
