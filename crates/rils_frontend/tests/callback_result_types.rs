use rils_frontend::{
    Type,
    analysis::analyze_program,
    ast::{Expr, Stmt},
    lex, parse,
};

#[test]
fn callback_signatures_determine_numeric_inputs_and_generic_results() {
    let program = parse(lex(include_str!("fixtures/callback_result_types.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for statement in &program.statements {
        let (expression, expected) = match statement {
            Stmt::Let {
                pattern,
                initializer,
                ..
            } if pattern
                .simple_binding()
                .is_some_and(|(n, ..)| n == "combined_result") =>
            {
                (initializer, Type::I32)
            }
            Stmt::Let {
                pattern,
                initializer,
                ..
            } if pattern
                .simple_binding()
                .is_some_and(|(n, ..)| n == "numeric_result") =>
            {
                (initializer, Type::Option(Box::new(Type::USIZE)))
            }
            Stmt::Let {
                pattern,
                initializer,
                ..
            } if pattern
                .simple_binding()
                .is_some_and(|(n, ..)| n == "floating_result") =>
            {
                (initializer, Type::Option(Box::new(Type::I32)))
            }
            Stmt::Let {
                pattern,
                initializer,
                ..
            } if pattern
                .simple_binding()
                .is_some_and(|(n, ..)| n == "generic_result") =>
            {
                (
                    initializer,
                    Type::Result(Box::new(Type::I32), Box::new(Type::String)),
                )
            }
            Stmt::Function { name, body, .. } if name == "map_error" => {
                let Some(Stmt::Expr { expression, .. }) = body.statements.last() else {
                    panic!("function tail")
                };
                (
                    expression,
                    Type::Result(
                        Box::new(Type::Variable("T".into())),
                        Box::new(Type::Variable("E".into())),
                    ),
                )
            }
            _ => continue,
        };
        assert!(
            analysis
                .typeck_results
                .expression_ids_at(expression.span())
                .iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected)),
            "expected {expected} at {:?}",
            expression.span()
        );
    }
}

#[test]
fn generic_callback_arguments_keep_the_call_site_parameter_scope() {
    let program = parse(lex(include_str!("fixtures/callback_result_types.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let function = program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Stmt::Function { name, body, .. } if name == "map_error" => Some(body),
            _ => None,
        })
        .unwrap();
    let Some(Stmt::Expr {
        expression: Expr::Call { arguments, .. },
        ..
    }) = function.statements.last()
    else {
        panic!("generic callback call");
    };
    let callback = &arguments[0];
    let expected = Type::function(vec![Type::Variable("E".into())], Type::Variable("E".into()));
    assert!(
        analysis
            .typeck_results
            .expression_ids_at(callback.span())
            .iter()
            .any(|id| { analysis.typeck_results.expression_type(*id) == Some(&expected) }),
        "callback must use its call site's E, not pass<T>'s unrelated T"
    );
}
