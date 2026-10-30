use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn sequence_search_constraints_are_visible_to_shared_analysis() {
    let member = rils_builtins::builtin("Vec")
        .unwrap()
        .member("contains")
        .unwrap();
    assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Shared));
    assert!(member.native_symbol.is_some());
    assert!(rils_builtins::sequence_view_member(member, false));

    let valid = parse(lex(include_str!("fixtures/sequence_search/valid.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&valid);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let invalid =
        parse(lex(include_str!("fixtures/sequence_search/invalid.rils")).unwrap()).unwrap();
    let analysis = analyze_program(&invalid);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("PartialEq"))
        .collect::<Vec<_>>();
    assert!(errors.len() >= 2, "{:?}", analysis.diagnostics);
}
