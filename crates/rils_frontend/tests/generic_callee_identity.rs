use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn generic_calls_check_the_resolved_local_function() {
    for (source, expected) in [
        (
            include_str!("fixtures/generic_callee_identity/shadowing.rils"),
            None,
        ),
        (
            include_str!("fixtures/generic_callee_identity/unrelated_bound.rils"),
            None,
        ),
        (
            include_str!("fixtures/generic_callee_identity/unrelated_signature.rils"),
            None,
        ),
        (
            include_str!("fixtures/generic_callee_identity/wrong_arity.rils"),
            Some("expects 1 type arguments"),
        ),
        (
            include_str!("fixtures/generic_callee_identity/required_bound.rils"),
            Some("does not implement required trait `Copy`"),
        ),
        (
            include_str!("fixtures/generic_callee_identity/inferred_bound.rils"),
            Some("does not implement required trait `Copy`"),
        ),
        (
            include_str!("fixtures/generic_callee_identity/non_generic.rils"),
            Some("expects 0 type arguments"),
        ),
        (
            include_str!("fixtures/generic_callee_identity/conflicting_argument.rils"),
            Some("argument expects `i32`, found `bool`"),
        ),
    ] {
        let analysis = analyze_program(&parse(lex(source).unwrap()).unwrap());
        if let Some(expected) = expected {
            assert!(
                analysis
                    .diagnostics
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{source}\n{:?}",
                analysis.diagnostics
            );
        } else {
            assert!(
                analysis.first_error().is_none(),
                "{source}\n{:?}",
                analysis.diagnostics
            );
        }
    }
}

#[test]
fn explicit_parameter_order_comes_from_the_local_definition() {
    let source = include_str!("fixtures/generic_callee_identity/parameter_order.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.first_error().is_none(),
        "{:?}",
        analysis.diagnostics
    );
    let rils_frontend::ast::Stmt::Let { initializer, .. } = &program.statements[1] else {
        panic!("answer binding")
    };
    let expected =
        rils_frontend::Type::Tuple(vec![rils_frontend::Type::I32, rils_frontend::Type::Bool]);
    assert!(
        analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected))
    );
}

#[test]
fn cross_file_generic_checks_and_references_keep_source_identities() {
    let mut sources = rils_frontend::SourceDatabase::default();
    let mut modules = rils_frontend::ModuleGraph::default();
    let mut syntax = rils_frontend::ProjectSyntax::default();
    let mut ids = Vec::new();
    for (name, source) in [
        (
            "api",
            include_str!("fixtures/generic_callee_identity/project/api.rils"),
        ),
        (
            "consumer",
            include_str!("fixtures/generic_callee_identity/project/consumer.rils"),
        ),
    ] {
        let id = sources.set_source(format!("{name}.rils"), source);
        let module = modules.register(name, id);
        syntax.insert_module(module, sources.parse(id).unwrap());
        ids.push(id);
    }
    let analysis = rils_frontend::analyze_project_with_host(
        &syntax,
        &modules,
        &rils_host::HostContract::new(),
    );
    let source = include_str!("fixtures/generic_callee_identity/project/consumer.rils");
    let errors = &analysis.diagnostics;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].message.contains("expects 1 type arguments"),
        "{errors:?}"
    );
    assert_eq!(errors[0].span.source, ids[1]);
    assert_eq!(
        &source[errors[0].span.start..errors[0].span.end],
        "select::<i32, bool>"
    );
    let imported = analysis
        .symbols
        .iter()
        .find(|symbol| {
            !symbol.is_definition && symbol.name == "choose" && symbol.span.source == ids[1]
        })
        .expect("qualified generic reference");
    assert_eq!(imported.definition_span.unwrap().source, ids[0]);
    assert_eq!(&source[imported.span.start..imported.span.end], "choose");
}
