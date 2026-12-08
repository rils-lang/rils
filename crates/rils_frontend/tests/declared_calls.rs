use rils_frontend::{Type, analysis::analyze_program, ast::Stmt, lex, parse};

fn assert_initializers(source: &str, expected: &[(&str, Type)]) {
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut statements = program.statements.iter().collect::<Vec<_>>();
    let mut index = 0;
    while index < statements.len() {
        if let Stmt::Module {
            statements: Some(children),
            ..
        } = statements[index]
        {
            statements.extend(children);
        }
        if let Stmt::Function { body, .. } = statements[index] {
            statements.extend(&body.statements);
        }
        index += 1;
    }
    for (binding, expected) in expected {
        let initializer = statements
            .iter()
            .find_map(|statement| match statement {
                Stmt::Let {
                    pattern,
                    initializer,
                    ..
                } if pattern
                    .simple_binding()
                    .is_some_and(|(name, ..)| name == *binding) =>
                {
                    Some(initializer)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing binding {binding}"));
        let actual = analysis
            .typeck_results
            .expression_ids_at(initializer.span())
            .iter()
            .filter_map(|id| analysis.typeck_results.expression_type(*id))
            .collect::<Vec<_>>();
        assert!(
            actual.contains(&expected),
            "{binding}: {actual:?}, expected {expected}"
        );
    }
}

#[test]
fn user_functions_keep_their_own_signatures_when_shadowing_prelude_names() {
    assert_initializers(
        include_str!("fixtures/declared_calls/shadowed.rils"),
        &[
            ("ok", Type::String),
            ("error", Type::I32),
            ("copied", Type::Bool),
            ("type_name", Type::I32),
            ("some", Type::String),
            ("none", Type::I32),
        ],
    );
}

#[test]
fn imported_aliases_use_the_resolved_function_signature() {
    assert_initializers(
        include_str!("fixtures/declared_calls/aliases.rils"),
        &[
            ("ok", Type::String),
            ("error", Type::String),
            ("copied", Type::Option(Box::new(Type::I32))),
            ("native_copy", Type::Option(Box::new(Type::I32))),
            ("status", Type::Bool),
        ],
    );
}

#[test]
fn builtin_generic_results_and_variadic_calls_follow_their_declarations() {
    let nested = Type::Option(Box::new(Type::Result(
        Box::new(Type::Tuple(vec![Type::I32, Type::String])),
        Box::new(Type::Bool),
    )));
    assert_initializers(
        include_str!("fixtures/declared_calls/generic_and_variadic.rils"),
        &[
            ("direct", nested.clone()),
            ("aliased", nested.clone()),
            ("generic", nested),
            (
                "array",
                Type::Array {
                    element: Box::new(Type::Option(Box::new(Type::Tuple(vec![
                        Type::I32,
                        Type::Bool,
                    ])))),
                    length: 2,
                },
            ),
            ("present", Type::Bool),
            ("absent", Type::Bool),
            ("ok", Type::Bool),
            ("error", Type::Bool),
            ("empty_output", Type::Unit),
            ("multiple_output", Type::Unit),
        ],
    );
}

#[test]
fn builtin_calls_validate_generic_parameter_shapes_and_arity() {
    let source = include_str!("fixtures/declared_calls/invalid_arguments.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    for statement in &program.statements {
        let Stmt::Expr { expression, .. } = statement else {
            panic!("expected a call statement");
        };
        let span = expression.span();
        assert!(
            analysis.diagnostics.iter().any(|diagnostic| {
                diagnostic.span.start >= span.start && diagnostic.span.end <= span.end
            }),
            "expected invalid arguments for {}, found {:?}",
            &source[span.start..span.end],
            analysis.diagnostics,
        );
    }
}

#[test]
fn shadowing_functions_validate_their_own_arity_and_parameter_types() {
    let source = include_str!("fixtures/declared_calls/shadowed_invalid.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("function expects 0 arguments, found 1")
        }),
        "{:?}",
        analysis.diagnostics
    );
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("bool") && diagnostic.message.contains("i32")
        }),
        "{:?}",
        analysis.diagnostics
    );
}
