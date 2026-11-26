use rils_frontend::{
    analysis::{SymbolKind, analyze},
    lex, parse,
};

#[test]
fn scalar_patterns_use_the_matched_type_for_coverage() {
    let source = include_str!("fixtures/enum_pattern_identities/numeric_context.rils");
    let analysis = analyze(source).unwrap();
    let warnings: Vec<_> = analysis
        .diagnostics
        .iter()
        .map(|d| {
            assert_eq!(d.message, "unreachable match arm");
            &source[d.span.start..d.span.end]
        })
        .collect();
    assert_eq!(
        warnings,
        ["Some(Code)", "Some(1u8)", "16777217.0f32", "0.0f32"]
    );
}

#[test]
fn constant_patterns_keep_declaration_identity_and_literal_coverage() {
    let source = include_str!("fixtures/enum_pattern_identities/constants.rils");
    let analysis = analyze(source).unwrap();
    let declaration = source.find("YES: bool").unwrap();
    for usage in ["Active)", "YES =>"] {
        let start = source.find(usage).unwrap();
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.span.start == start)
            .unwrap();
        assert!(!symbol.is_definition);
        assert_eq!(symbol.kind, SymbolKind::Variable);
        let target = analysis.def_map.definition_at(symbol.span).unwrap();
        assert_eq!(target.span.start, declaration);
    }
    let diagnostics = &analysis.diagnostics;
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    for (message, text) in [
        ("unreachable match arm", "Some(true)"),
        ("missing false", "value"),
    ] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains(message) && &source[d.span.start..d.span.end] == text),
            "{diagnostics:?}"
        );
    }
}

#[test]
fn enum_pattern_identities_preserve_variant_navigation_and_payload_types() {
    let source = include_str!("fixtures/enum_pattern_identities/navigation.rils");
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (usage, declaration) in [("Present(number)", "Some(i32)"), ("Absent =>", "None }")] {
        let span = source.find(usage).unwrap();
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.span.start == span)
            .unwrap();
        assert_eq!(symbol.kind, SymbolKind::Variant);
        assert_eq!(
            symbol.definition_span.unwrap().start,
            source.find(declaration).unwrap()
        );
    }
}

#[test]
fn enum_pattern_identities_reject_missing_branches_wrong_shapes_and_ownership_errors() {
    for (source, message) in [
        (
            include_str!("fixtures/enum_pattern_identities/missing_user.rils"),
            "missing Pending",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/missing.rils"),
            "missing Some",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/wrong_owner.rils"),
            "does not belong",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/wrong_shape.rils"),
            "pattern shape",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/unknown_field.rils"),
            "unknown pattern field `z`",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/missing_field.rils"),
            "must cover all fields",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/moved.rils"),
            "moved value",
        ),
        (
            include_str!("fixtures/enum_pattern_identities/escape.rils"),
            "reference",
        ),
    ] {
        let analysis = analyze(source).unwrap();
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(message)),
            "expected {message}: {:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn enum_pattern_identities_parser_keeps_uniform_syntax() {
    let program = parse(
        lex(include_str!(
            "fixtures/enum_pattern_identities/wrong_shape.rils"
        ))
        .unwrap(),
    )
    .unwrap();
    let rils_frontend::ast::Stmt::Function { body, .. } = &program.statements[0] else {
        panic!("function")
    };
    let rils_frontend::ast::Stmt::Expr {
        expression: rils_frontend::ast::Expr::Match { arms, .. },
        ..
    } = &body.statements[0]
    else {
        panic!("match")
    };
    assert!(matches!(
        arms[0].pattern,
        rils_frontend::ast::Pattern::TupleVariant { .. }
    ));
    assert!(matches!(
        arms[1].pattern,
        rils_frontend::ast::Pattern::Binding { .. }
    ));
}
