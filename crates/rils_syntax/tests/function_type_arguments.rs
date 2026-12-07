use rils_syntax::{
    ast::{Expr, Stmt},
    lexer::lex,
    parser::parse,
};

#[test]
fn parses_terminal_and_associated_explicit_arguments_without_losing_spans() {
    let source = include_str!("fixtures/function_type_arguments.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    for (statement, expected) in program.statements.iter().zip([
        "make::<bool>",
        "crate::factory::<Vec<i32>>",
        "super::choose::<char, i32>",
        "Box::<i32>::new",
    ]) {
        let Stmt::Expr { expression, .. } = statement else {
            panic!("expression")
        };
        let path = match expression {
            Expr::Call { callee, .. } => callee.as_ref(),
            expression => expression,
        };
        assert!(matches!(path, Expr::GenericPath { .. }));
        assert_eq!(&source[path.span().start..path.span().end], expected);
    }
}

#[test]
fn parses_dual_owner_and_method_type_arguments_and_rejects_module_arguments() {
    let source = "crate::m::Owner::<i32>::method::<bool>()";
    let program = parse(lex(source).unwrap()).unwrap();
    let Stmt::Expr {
        expression: Expr::Call { callee, .. },
        ..
    } = &program.statements[0]
    else {
        panic!("expected call");
    };
    let Expr::GenericPath {
        segments,
        owner_arguments,
        arguments,
        member_span,
        span,
    } = callee.as_ref()
    else {
        panic!("expected generic path");
    };
    assert_eq!(segments, &["crate", "m", "Owner", "method"]);
    assert_eq!(owner_arguments, &[rils_syntax::Type::I32]);
    assert_eq!(arguments, &[rils_syntax::Type::Bool]);
    assert_eq!(&source[member_span.start..member_span.end], "method");
    assert_eq!(
        &source[span.start..span.end],
        "crate::m::Owner::<i32>::method::<bool>"
    );

    for invalid in [
        "m::<i32>::Owner::method()",
        "A::<i32>::B::<bool>::c::<char>()",
        "Owner::<i32>::<bool>::method()",
    ] {
        assert!(parse(lex(invalid).unwrap()).is_err(), "{invalid}");
    }
}
