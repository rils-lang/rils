use rils_frontend::{
    Type, analysis::analyze_program, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn sum_names_resolve_in_the_declaring_module_and_keep_editor_identity() {
    let program = parse(lex(include_str!("fixtures/sum_shadowing.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let module = ["custom".into()];
    assert_eq!(
        resolver.resolve(&Type::named("Option"), &module),
        Type::named("custom::Option")
    );
    assert_eq!(
        resolver.resolve(&Type::named("Nested"), &module),
        Type::Option(Box::new(Type::Result(
            Box::new(Type::named("custom::Option")),
            Box::new(Type::Named {
                name: "custom::Result".into(),
                arguments: vec![Type::I32]
            }),
        ))),
    );
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for name in ["Option", "Result"] {
        let definition = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .unwrap();
        let references: Vec<_> = analysis
            .symbols
            .iter()
            .filter(|symbol| {
                !symbol.is_definition
                    && symbol.name == name
                    && matches!(
                        symbol.container.as_ref(),
                        Some(rils_frontend::analysis::SymbolContainer::Module(path))
                            if path == "custom"
                    )
            })
            .collect();
        assert!(!references.is_empty(), "{name}");
        for reference in references {
            assert_eq!(reference.definition_span, Some(definition.span), "{name}");
        }
    }
}
