use rils_frontend::{analysis::analyze_program, lex, parse};

#[test]
fn explicit_dereference_checks_only_the_followed_reference() {
    let valid = include_str!("fixtures/shared_reference_extraction/one_dereference.rils");
    let analysis = analyze_program(&parse(lex(valid).unwrap()).unwrap());
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let invalid = include_str!("fixtures/shared_reference_extraction/one_dereference_invalid.rils");
    let analysis = analyze_program(&parse(lex(invalid).unwrap()).unwrap());
    let error = analysis
        .first_error()
        .expect("shared extraction must be rejected");
    assert!(error.message.contains("cannot extract a mutable reference"));
    assert_eq!(&invalid[error.span.start..error.span.end], "*input");
}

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

#[test]
fn explicit_clone_calls_resolve_trait_aliases_and_actual_field_types() {
    let source = include_str!("fixtures/shared_reference_extraction/clone_qualified.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("clone a mutable reference"))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 4, "{:?}", analysis.diagnostics);
}

#[test]
fn standalone_trait_clone_checks_its_shared_argument() {
    let invalid = include_str!("fixtures/shared_reference_extraction/clone_trait_only.rils");
    let program = parse(lex(invalid).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("clone a mutable reference"))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 1, "{:?}", analysis.diagnostics);
    assert!(
        analysis
            .first_error()
            .is_some_and(|error| error.message.contains("clone a mutable reference")),
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        &invalid[errors[0].span.start..errors[0].span.end],
        "Clone::clone(&value)"
    );

    let valid = include_str!("fixtures/shared_reference_extraction/clone_trait_shared.rils");
    let program = parse(lex(valid).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis
            .diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.message.contains("clone a mutable reference")),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn unrelated_clone_methods_are_not_treated_as_the_standard_trait() {
    for source in [
        include_str!("fixtures/shared_reference_extraction/clone_inherent.rils"),
        include_str!("fixtures/shared_reference_extraction/clone_shadowed_trait.rils"),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.message.contains("clone a mutable reference")),
            "{:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn qualified_standard_trait_is_distinct_from_a_shadowing_trait() {
    let source = include_str!("fixtures/shared_reference_extraction/clone_shadowed_builtin.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let errors = analysis
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("clone a mutable reference"))
        .collect::<Vec<_>>();
    assert_eq!(errors.len(), 2, "{:?}", analysis.diagnostics);
}

#[test]
fn shared_projection_rejects_standard_containers_holding_mut_refs_and_unresolved_types() {
    let container_source = r#"
        struct Holder<T> { value: T }
        fn f() {
            let mut n = 0;
            let mut items: Vec<&mut i32> = Vec::new();
            items.push(&mut n);
            let holder = Holder { value: items };
            let shared = &holder;
            let _extracted = shared.value;
        }
    "#;
    let analysis = analyze_program(&parse(lex(container_source).unwrap()).unwrap());
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("cannot extract a mutable reference through a shared reference")
        }),
        "{:?}",
        analysis.diagnostics
    );

    let unresolved_source = r#"
        fn f(input: &MissingType) {
            let _x = *input;
        }
    "#;
    let analysis = analyze_program(&parse(lex(unresolved_source).unwrap()).unwrap());
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("cannot verify shared reference permissions for unresolved type")
        }),
        "{:?}",
        analysis.diagnostics
    );
}
