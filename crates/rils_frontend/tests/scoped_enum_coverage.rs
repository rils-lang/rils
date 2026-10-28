use rils_frontend::{analysis::analyze_program, lex, parse};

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
