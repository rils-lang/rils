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
