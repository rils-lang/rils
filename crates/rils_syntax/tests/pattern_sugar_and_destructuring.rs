use rils_syntax::{
    ast::{Expr, Pattern, Stmt},
    lex, parse,
};

#[test]
fn parses_pattern_sugar_destructuring_and_mut_bindings() {
    let source = include_str!("fixtures/pattern_sugar_and_destructuring.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let Stmt::Function { body, .. } = program.statements.last().unwrap() else {
        panic!("expected demo function");
    };

    assert!(matches!(
        &body.statements[0],
        Stmt::Let {
            pattern: Pattern::Tuple { elements, .. },
            type_annotation: Some(_),
            else_branch: None,
            ..
        } if matches!(&elements[0], Pattern::Binding { name, mutable: true, .. } if name == "a")
            && matches!(&elements[1], Pattern::Binding { name, mutable: false, .. } if name == "b")
    ));

    assert!(matches!(
        &body.statements[2],
        Stmt::Let {
            pattern: Pattern::Record { fields, .. },
            ..
        } if matches!(&fields[0].1, Pattern::Binding { name, mutable: true, .. } if name == "x")
    ));

    assert!(matches!(
        &body.statements[5],
        Stmt::Let {
            pattern: Pattern::TupleVariant { .. },
            else_branch: Some(_),
            ..
        }
    ));

    assert!(matches!(
        &body.statements[7],
        Stmt::Let {
            initializer: Expr::IfLet {
                else_branch: Some(else_1),
                ..
            },
            ..
        } if matches!(
            else_1.as_ref(),
            Expr::IfLet {
                else_branch: Some(else_2),
                ..
            } if matches!(else_2.as_ref(), Expr::If { else_branch: Some(_), .. })
        )
    ));

    assert!(matches!(
        &body.statements[10],
        Stmt::WhileLet {
            pattern: Pattern::TupleVariant { .. },
            ..
        }
    ));

    assert!(matches!(
        &body.statements[11],
        Stmt::For {
            pattern: Pattern::Tuple { .. },
            ..
        }
    ));
}

#[test]
fn rejects_invalid_pattern_sugar_and_mut_pattern_forms() {
    let cases = [
        ("mut wildcard", "let mut _ = 1;"),
        ("mut tuple variant", "if let mut Some(x) = opt {}"),
        ("mut path", "if let mut Color::Red = c {}"),
        ("mut before field colon", "let Point { mut x: y } = p;"),
        ("destructuring const", "const (a, b): (i32, i32) = (1, 2);"),
        (
            "destructuring static",
            "static (a, b): (i32, i32) = (1, 2);",
        ),
        ("const else", "const X: i32 = 1 else { return; };"),
        ("static else", "static X: i32 = 1 else { return; };"),
        ("let else non-block", "fn f() { let Some(x) = opt else 0; }"),
        (
            "while let missing eq",
            "fn f() { while let Some(x) opt {} }",
        ),
        ("if let missing eq", "fn f() { if let Some(x) opt {} }"),
    ];

    for (label, source) in cases {
        let tokens = lex(source).unwrap();
        assert!(
            parse(tokens).is_err(),
            "case `{label}` should have failed to parse: {source}"
        );
    }
}

#[test]
fn editor_parser_recovers_empty_match_and_blockless_if_let_while_strict_rejects() {
    use rils_syntax::{
        SourceId, lex_with_source_id,
        parser::{ParseCapabilities, parse_for_editor},
    };

    let cases = [
        ("empty match", "fn f(x: i32) { match x {} }"),
        ("match without braces", "fn f(x: i32) { match x }"),
        (
            "match partial arm",
            "fn f(x: Option<i32>) { match x { Some(v) } }",
        ),
        (
            "if let without braces",
            "fn f(x: Option<i32>) { if let Some(v) = x }",
        ),
        (
            "while let without braces",
            "fn f(x: Option<i32>) { while let Some(v) = x }",
        ),
    ];

    for (label, source) in cases {
        let strict_tokens = lex(source).unwrap();
        assert!(
            parse(strict_tokens).is_err(),
            "strict parser must reject `{label}`: {source}"
        );
        let source_id = SourceId::new(1);
        let editor_tokens = lex_with_source_id(source, source_id).unwrap();
        assert!(
            parse_for_editor(
                editor_tokens,
                &[],
                &[],
                ParseCapabilities::USER,
                (source_id, source),
            )
            .is_ok(),
            "editor parser must recover `{label}`: {source}"
        );
    }
}
