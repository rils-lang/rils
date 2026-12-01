use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn formatting_uses_canonical_declarations_and_owner_bounds() {
    for (source, valid) in [
        (include_str!("fixtures/format_contracts/valid.rils"), true),
        (
            include_str!("fixtures/format_contracts/trait_identity.rils"),
            false,
        ),
        (
            include_str!("fixtures/format_contracts/shadowed_type.rils"),
            false,
        ),
        (
            include_str!("fixtures/format_contracts/owner_bound.rils"),
            false,
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        if valid {
            assert!(
                analysis.diagnostics.is_empty(),
                "{:#?}",
                analysis.diagnostics
            );
        } else {
            assert!(
                analysis
                    .diagnostics
                    .iter()
                    .any(|error| error.message.contains("does not implement `Debug`")),
                "{source}\n{:#?}",
                analysis.diagnostics
            );
        }
    }
}
