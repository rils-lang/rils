use rils_frontend::{Type, analysis::analyze_program, ast::Stmt, lex, parse};

#[test]
fn variant_payloads_obey_the_instantiated_enum_type() {
    let source = include_str!("fixtures/generic_enum_inference/alias_payload.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors: Vec<_> = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.severity == rils_frontend::analysis::DiagnosticSeverity::Error
        })
        .collect();
    let invalid = [
        "\"\"",
        "\"explicit\"",
        "\"named\"",
        "\"indirect\"",
        "\"fixed\"",
        "\"native\"",
    ];
    for literal in invalid {
        assert!(
            errors
                .iter()
                .any(|error| &source[error.span.start..error.span.end] == literal
                    && error.message.contains("expects `i32`, found `string`")),
            "{literal}: {errors:?}"
        );
    }
    assert_eq!(errors.len(), invalid.len(), "{errors:?}");
}

#[test]
fn enum_constructors_and_patterns_keep_concrete_type_arguments() {
    for (source, expected) in [
        (
            include_str!("fixtures/generic_enum_inference/nested.rils"),
            Type::Named {
                name: "Choice".into(),
                arguments: vec![Type::Option(Box::new(Type::I32))],
            },
        ),
        (
            include_str!("fixtures/generic_enum_inference/explicit.rils"),
            Type::Named {
                name: "Choice".into(),
                arguments: vec![Type::I32],
            },
        ),
        (
            include_str!("fixtures/generic_enum_inference/pattern.rils"),
            Type::I32,
        ),
        (
            include_str!("fixtures/generic_enum_inference/modules.rils"),
            Type::Named {
                name: "left::Choice".into(),
                arguments: vec![Type::Option(Box::new(Type::I32))],
            },
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        let Some(Stmt::Expr { expression, .. }) = program.statements.last() else {
            panic!("fixture expression");
        };
        let ids = analysis.typeck_results.expression_ids_at(expression.span());
        assert!(
            ids.iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected)),
            "{source}"
        );
    }
}

#[test]
fn annotations_reach_nested_constructor_expressions_for_every_consumer() {
    let source = include_str!("fixtures/generic_enum_inference/contextual.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let resolver =
        rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for statement in &program.statements {
        let Stmt::Let {
            type_annotation: Some(expected),
            initializer: value,
            ..
        } = statement
        else {
            continue;
        };
        let expected = resolver.resolve(expected, &[]);
        let ids = analysis.typeck_results.expression_ids_at(value.span());
        assert!(
            ids.iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected)),
            "{expected}: {source}"
        );
        if let rils_frontend::ast::Expr::RecordLiteral { fields, .. } = value
            && let rils_frontend::ast::Expr::Call { arguments, .. } = &fields[0].value
        {
            let ids = analysis
                .typeck_results
                .expression_ids_at(arguments[0].span());
            let expected = Type::Named {
                name: "Choice".into(),
                arguments: vec![Type::I32],
            };
            assert!(
                ids.iter()
                    .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected))
            );
        }
    }
}
