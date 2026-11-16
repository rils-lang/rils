#[test]
fn structural_sequence_impls_are_reserved_for_builtin_declarations() {
    let source = include_str!("fixtures/builtin_impls/structural.rils");
    let tokens = rils_syntax::lex(source).unwrap();
    assert!(rils_syntax::parser::parse_builtin_declarations(tokens.clone()).is_ok());
    assert!(rils_syntax::parse(tokens).is_err());
}
