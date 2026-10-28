use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn declared_method_bounds_are_checked_by_shared_analysis() {
    for (source, valid) in [
        (
            include_str!("fixtures/method_requirements/valid.rils"),
            true,
        ),
        (
            include_str!("fixtures/method_requirements/non_copy.rils"),
            false,
        ),
        (
            include_str!("fixtures/method_requirements/missing_bound.rils"),
            false,
        ),
        (
            include_str!("fixtures/method_requirements/path_non_copy.rils"),
            false,
        ),
        (
            include_str!("fixtures/method_requirements/bound_non_copy.rils"),
            false,
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        if valid {
            assert!(
                analysis.diagnostics.is_empty(),
                "{:?}",
                analysis.diagnostics
            );
        } else {
            assert!(
                analysis
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains("required trait `Copy`")),
                "{source}\n{:?}",
                analysis.diagnostics
            );
        }
    }
}
