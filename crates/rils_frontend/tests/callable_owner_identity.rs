use rils_frontend::{analysis::analyze_program, ast::Stmt, lex, parse, semantic::ResolvedCall};

#[test]
fn native_owners_do_not_resolve_to_user_methods_with_the_same_short_name() {
    let program =
        parse(lex(include_str!("fixtures/callable_owner_identity.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for statement in &program.statements {
        let Stmt::Let {
            pattern,
            initializer,
            ..
        } = statement
        else {
            continue;
        };
        let Some((name, ..)) = pattern.simple_binding() else {
            continue;
        };
        let ids = analysis
            .typeck_results
            .expression_ids_at(initializer.span());
        assert!(!ids.is_empty());
        for id in ids {
            match name {
                "declared" => assert!(analysis.typeck_results.resolved_value(*id).is_some()),
                "native" => assert!(analysis.typeck_results.resolved_value(*id).is_none()),
                "direct" | "qualified" => assert!(
                    matches!(
                        analysis.typeck_results.resolved_call(*id),
                        Some(ResolvedCall::Native { .. })
                    ),
                    "{name}: {:?}",
                    analysis.typeck_results.resolved_call(*id)
                ),
                _ => {}
            }
        }
    }
}
