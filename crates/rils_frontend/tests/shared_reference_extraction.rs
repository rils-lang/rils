use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn shared_paths_cannot_extract_mutable_references() {
    let source = include_str!("fixtures/shared_reference_extraction/invalid.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic
                .message
                .contains("cannot extract a mutable reference through a shared reference")
        })
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 7, "{:?}", analysis.diagnostics);
}

#[test]
fn owned_projections_and_shared_reborrows_remain_valid() {
    let source = include_str!("fixtures/shared_reference_extraction/valid.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn mutable_outer_reference_cannot_bypass_nested_shared_reference() {
    let source = include_str!("fixtures/shared_reference_extraction/nested_shared.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("cannot assign through immutable place")),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn borrowed_pattern_preserves_mutability_through_nested_dereferences() {
    let source = include_str!("fixtures/shared_reference_extraction/patterns.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("shared reference"))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 1, "{:?}", analysis.diagnostics);
}

#[test]
fn cloning_through_shared_receiver_cannot_duplicate_mutable_reference() {
    let source = include_str!("fixtures/shared_reference_extraction/clone.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("clone a mutable reference"))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 1, "{:?}", analysis.diagnostics);
}
