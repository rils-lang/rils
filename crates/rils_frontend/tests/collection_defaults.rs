use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn a_concrete_alias_default_retains_its_element_type() {
    let source = include_str!("fixtures/collection_defaults/alias_mismatch.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("i32") && diagnostic.message.contains("bool")
        }),
        "{:?}",
        analysis.diagnostics
    );
}
