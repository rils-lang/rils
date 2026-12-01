use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn alias_calls_preserve_fixed_types_and_method_requirements() {
    for (source, expected) in [
        (
            include_str!("fixtures/alias_associated_calls/fixed_type.rils"),
            "i32",
        ),
        (
            include_str!("fixtures/alias_associated_calls/key_bound.rils"),
            "required trait `Eq`",
        ),
        (
            include_str!("fixtures/alias_associated_calls/generic_bound.rils"),
            "required trait `Hash`",
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "{source}\n{:?}",
            analysis.diagnostics
        );
    }
}
