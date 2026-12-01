use rils_frontend::{
    Type, analysis::analyze_program, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn qualified_associated_types_distinguish_trait_arguments() {
    let source = include_str!("fixtures/generic_trait_projections.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for (argument, expected) in [(Type::I32, Type::I32), (Type::Bool, Type::Bool)] {
        let projection = Type::Associated {
            base: Box::new(Type::named("Value")),
            trait_name: Some("Convert".into()),
            trait_arguments: vec![argument],
            name: "Output".into(),
            arguments: vec![],
        };
        assert_eq!(resolver.resolve(&projection, &[]), expected);
    }
}

#[test]
fn builtin_trait_member_preserves_rhs_type() {
    let program = parse(lex("").unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let required = Type::Named {
        name: "PartialEq".into(),
        arguments: vec![Type::Bool],
    };
    let signature = resolver
        .trait_member_type(&required, &Type::I32, "eq")
        .unwrap();
    assert_eq!(
        signature,
        Type::function(
            vec![Type::Reference {
                mutable: false,
                inner: Box::new(Type::Bool)
            },],
            Type::Bool
        )
    );
}
