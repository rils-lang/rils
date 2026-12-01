use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn structural_coverage_preserves_correlations_and_reports_missing_fields() {
    let source = include_str!("fixtures/scoped_enum_coverage/structural.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let messages = analysis
        .diagnostics
        .iter()
        .map(|d| (d.message.as_str(), &source[d.span.start..d.span.end]))
        .collect::<Vec<_>>();
    assert_eq!(
        messages,
        [
            ("non-exhaustive match; missing Both(false, _)", "value"),
            ("non-exhaustive match; missing Both(false, true)", "value"),
            (
                "non-exhaustive match; missing Some(Packet { code: _ })",
                "value"
            ),
            ("unreachable match arm", "Pair::Both(true, _)"),
        ]
    );
}

#[test]
fn imported_enum_aliases_keep_their_own_exhaustiveness_domain() {
    for (source, missing) in [
        (
            include_str!("fixtures/scoped_enum_coverage/missing_inner.rils"),
            "missing Second",
        ),
        (
            include_str!("fixtures/scoped_enum_coverage/missing_nested.rils"),
            "Some(Second)",
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        let errors = analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("non-exhaustive match"))
            .collect::<Vec<_>>();
        assert_eq!(errors.len(), 1, "{source}\n{:?}", analysis.diagnostics);
        assert!(errors[0].message.contains(missing), "{:?}", errors[0]);
        assert!(!errors[0].message.contains("Root"), "{:?}", errors[0]);
    }
}
