use rils_frontend::{Type, analysis::analyze_program, ast::Stmt, lex, parse};

#[test]
fn analyzer_retains_declared_parameter_order_and_independent_call_contexts() {
    let program = parse(lex(include_str!("fixtures/generic_functions.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let expected = [
        Type::Tuple(vec![Type::I32, Type::Bool]),
        Type::Bool,
        Type::function(vec![], Type::Char),
        Type::I32,
    ];
    for (initializer, ty) in program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Let { initializer, .. } => Some(initializer),
            _ => None,
        })
        .zip(expected)
    {
        assert!(
            analysis
                .typeck_results
                .expression_ids_at(initializer.span())
                .iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&ty)),
            "expected {ty}"
        );
    }
}
