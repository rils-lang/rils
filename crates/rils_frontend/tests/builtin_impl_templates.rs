use rils_frontend::{
    Type,
    analysis::analyze,
    lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

fn cursor(item: Type) -> Type {
    Type::Named {
        name: "Cursor".into(),
        arguments: vec![item],
    }
}
fn projection(target: Type, name: &str) -> Type {
    Type::Associated {
        base: Box::new(target),
        trait_name: Some("IntoIterator".into()),
        trait_arguments: Vec::new(),
        name: name.into(),
        arguments: Vec::new(),
    }
}

#[test]
fn builtin_impl_templates_select_only_satisfied_targets_and_preserve_projections() {
    let program = parse(
        lex(include_str!(
            "fixtures/builtin_impl_templates/declarations.rils"
        ))
        .unwrap(),
    )
    .unwrap();
    let declarations = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let target = cursor(Type::I32);
    assert_eq!(
        declarations.trait_obligation(&Type::Variable("Any".into()), &Type::named("Iterator")),
        TraitObligation::Unsatisfied,
    );
    let abstract_receiver = Type::BoundVariable {
        name: "I".into(),
        bounds: vec![Type::named("Iterator")],
    };
    assert!(matches!(
        declarations.resolve_canonical(&projection(abstract_receiver, "Item")),
        Type::Associated { name, .. } if name == "Item"
    ));
    assert_eq!(
        declarations.trait_obligation(&target, &Type::named("IntoIterator")),
        TraitObligation::Satisfied
    );
    assert_eq!(
        declarations.resolve_canonical(&projection(target.clone(), "IntoIter")),
        target
    );
    assert_eq!(
        declarations.resolve_canonical(&projection(target.clone(), "Item")),
        Type::I32
    );
    assert!(
        declarations
            .builtin_impl_method(&target, None, "into_iter")
            .is_some()
    );
    assert!(
        declarations
            .builtin_impl_method(&cursor(Type::named("Missing")), None, "into_iter")
            .is_none()
    );
    assert!(
        declarations
            .builtin_impl_method(
                &Type::Named {
                    name: "Vec".into(),
                    arguments: vec![Type::I32]
                },
                Some(&Type::named("IntoIterator")),
                "into_iter"
            )
            .is_none()
    );
    assert!(
        declarations
            .builtin_impl_method(
                &Type::Reference {
                    mutable: true,
                    inner: Box::new(target)
                },
                Some(&Type::named("IntoIterator")),
                "into_iter"
            )
            .is_none()
    );
}

#[test]
fn builtin_impl_templates_derive_bounded_obligations_without_accepting_unbounded_values() {
    let declarations = DeclarationTypeResolver::default();
    let bound = Type::BoundVariable {
        name: "I".into(),
        bounds: vec![Type::named("Iterator")],
    };
    assert_eq!(
        declarations.trait_obligation(&bound, &Type::named("IntoIterator")),
        TraitObligation::Satisfied
    );
    assert_eq!(
        declarations.resolve_canonical(&projection(bound.clone(), "IntoIter")),
        bound
    );
    assert_eq!(
        declarations.trait_obligation(&Type::Variable("I".into()), &Type::named("IntoIterator")),
        TraitObligation::Unsatisfied
    );
}

#[test]
fn builtin_impl_templates_overlap_diagnostics_do_not_depend_on_declaration_order() {
    for source in [
        include_str!("fixtures/builtin_impl_templates/overlap.rils"),
        include_str!("fixtures/builtin_impl_templates/overlap_reverse.rils"),
    ] {
        let analysis = analyze(source).unwrap();
        assert!(
            analysis
                .impl_coherence_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("blanket implementation")),
            "{:?}",
            analysis.diagnostics
        );
        for diagnostic in &analysis.impl_coherence_diagnostics {
            assert_eq!(
                analysis
                    .diagnostics
                    .iter()
                    .filter(|item| *item == diagnostic)
                    .count(),
                1
            );
        }
    }
}

#[test]
fn builtin_impl_templates_do_not_reenter_recursive_alias_bounds() {
    let analysis = analyze(include_str!(
        "fixtures/builtin_impl_templates/recursive_alias.rils"
    ))
    .unwrap();
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("declared trait bounds")),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn builtin_impl_templates_apply_declared_receiver_ownership() {
    let analysis = analyze(include_str!("fixtures/builtin_impl_templates/moved.rils")).unwrap();
    assert!(
        analysis
            .ownership_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("moved value `original`")),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn builtin_impl_templates_preserve_mutable_cursor_items() {
    let analysis = analyze(include_str!(
        "fixtures/builtin_impl_templates/borrowed.rils"
    ))
    .unwrap();
    let symbols = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.is_definition && ["first", "cursor", "value"].contains(&symbol.name.as_str())
        })
        .map(|symbol| (&symbol.name, &symbol.inferred_type))
        .collect::<Vec<_>>();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}; bindings: {symbols:?}",
        analysis.diagnostics
    );
    let value = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "value")
        .unwrap();
    assert!(
        matches!(
            value.inferred_type,
            Some(Type::Reference { mutable: true, .. })
        ),
        "{symbols:?}"
    );
}

#[test]
fn builtin_impl_templates_keep_types_across_nested_calls_in_function_bodies() {
    let analysis = analyze(include_str!(
        "fixtures/builtin_impl_templates/nested_calls.rils"
    ))
    .unwrap();
    let bindings = analysis
        .symbols
        .iter()
        .filter(|symbol| {
            symbol.is_definition && ["cursor_factory", "cursor"].contains(&symbol.name.as_str())
        })
        .map(|symbol| (&symbol.name, &symbol.inferred_type))
        .collect::<Vec<_>>();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}; {bindings:?}",
        analysis.diagnostics
    );
}

#[test]
fn builtin_impl_templates_annotate_calls_and_publish_completion_signatures() {
    let source = include_str!("fixtures/builtin_impl_templates/declarations.rils");
    let analysis = analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis.typeck_results.has_builtin_impl_calls());
    let range = Type::Named {
        name: "Range".into(),
        arguments: vec![Type::I32],
    };
    assert_eq!(
        analysis
            .builtin_default_members(&range)
            .iter()
            .filter(|(_, name, _)| name == "into_iter")
            .count(),
        1
    );
    assert!(
        !analysis
            .native_trait_members(&range)
            .iter()
            .any(|(owner, name)| name == "into_iter"
                && rils_frontend::standard_library::builtin_trait_name(owner)
                    == Some("IntoIterator"))
    );
    for name in ["cursor_item", "range_item"] {
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .unwrap();
        assert_eq!(
            symbol.inferred_type,
            Some(Type::Option(Box::new(Type::I32))),
            "{name}"
        );
    }
    let range_item = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "inferred_range_item")
        .unwrap();
    assert_eq!(range_item.inferred_type, Some(Type::I32));
    assert!(analysis.builtin_default_members(&cursor(Type::I32)).iter().any(|(_, name, signature)| name == "into_iter" && matches!(signature, Type::Function { return_type, .. } if return_type.as_ref() == &cursor(Type::I32))));
}
