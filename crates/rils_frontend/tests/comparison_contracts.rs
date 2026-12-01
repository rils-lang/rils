use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn user_types_can_implement_declared_comparison_contracts() {
    let source = include_str!("fixtures/comparison_contracts.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn ordered_methods_check_their_declared_requirements() {
    let source = include_str!("fixtures/comparison_ordered_requirements.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let messages: Vec<_> = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|message| message.contains("required trait `Ord`")),
        "{messages:?}"
    );
}

#[test]
fn ordering_operators_require_partial_ord_for_concrete_and_generic_types() {
    let source = include_str!("fixtures/partial_ord_operator_requirements.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let messages: Vec<_> = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|message| message.contains("required trait `core::cmp::PartialOrd<")),
        "{messages:?}"
    );
}

#[test]
fn addition_requires_the_declared_generic_trait_bound() {
    let source = include_str!("fixtures/add_operator_requirements.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let messages: Vec<_> = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("required trait `Add"), "{messages:?}");
}
