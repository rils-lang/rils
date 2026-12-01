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
fn rejects_multiple_argument_groups_instead_of_overwriting_the_owner_arguments() {
    let error = parse(lex("Owner::<i32>::method::<bool>()").unwrap()).unwrap_err();
    assert!(
        error
            .message
            .contains("multiple explicit type argument groups")
    );
}
