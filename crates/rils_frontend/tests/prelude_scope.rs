use rils_frontend::{
    Type, analysis::analyze_program, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn prelude_scope_lexical_lookup_and_canonical_normalization_are_distinct() {
    let program = parse(lex(include_str!("fixtures/prelude_scope/types.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for (name, alias) in [
        ("Vec", "NativeVec"),
        ("Option", "NativeOption"),
        ("Default", "NativeDefault"),
    ] {
        let arguments = if name == "Default" {
            vec![]
        } else {
            vec![Type::I32]
        };
        let native = Type::from_builtin_name(name, &arguments).unwrap_or_else(|| Type::Named {
            name: name.into(),
            arguments: arguments.clone(),
        });
        assert_eq!(
            resolver.resolve(
                &Type::Named {
                    name: name.into(),
                    arguments: arguments.clone()
                },
                &[]
            ),
            Type::Named {
                name: format!("crate::{name}"),
                arguments: arguments.clone()
            }
        );
        assert_eq!(
            resolver.resolve(
                &Type::Named {
                    name: alias.into(),
                    arguments
                },
                &[]
            ),
            native
        );
        assert_eq!(resolver.resolve_canonical(&native), native);
    }
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let definition = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "Vec")
        .unwrap();
    let references: Vec<_> = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            !symbol.is_definition && symbol.name == "Vec" && symbol.span.start > definition.span.end
        })
        .collect();
    assert!(!references.is_empty());
    for reference in references {
        assert_eq!(reference.definition_span, Some(definition.span));
    }
}

#[test]
fn prelude_scope_keeps_real_duplicate_diagnostics() {
    for source in [
        include_str!("fixtures/prelude_scope/duplicate.rils"),
        include_str!("fixtures/prelude_scope/duplicate_import.rils"),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("already defined")),
            "{:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn prelude_scope_resolved_user_declarations_keep_semantic_checks() {
    for (source, expected) in [
        (
            include_str!("fixtures/prelude_scope/missing_trait_method.rils"),
            "required",
        ),
        (
            include_str!("fixtures/prelude_scope/incomplete_match.rils"),
            "non-exhaustive",
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "{:?}",
            analysis.diagnostics
        );
    }
}
