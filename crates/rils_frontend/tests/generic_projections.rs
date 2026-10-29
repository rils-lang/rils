use rils_frontend::{Type, lex, parse, semantic::DeclarationTypeResolver};

#[test]
fn projections_preserve_trait_identity_arguments_and_cycle_guards() {
    let program = parse(lex(include_str!("fixtures/generic_projections.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let target = Type::Named {
        name: "source::Holder".into(),
        arguments: vec![Type::Bool],
    };
    for (owner, name, arguments, expected) in [
        ("Imported", "Item", vec![], Type::Bool),
        ("source::Second", "Item", vec![], Type::I32),
        (
            "source::First",
            "Pair",
            vec![Type::Char],
            Type::Tuple(vec![Type::Bool, Type::Char]),
        ),
    ] {
        let projection = Type::Associated {
            base: Box::new(target.clone()),
            trait_name: Some(owner.into()),
            trait_arguments: vec![],
            name: name.into(),
            arguments,
        };
        assert_eq!(resolver.resolve(&projection, &[]), expected);
    }
    let ambiguous = Type::Associated {
        base: Box::new(target),
        trait_name: None,
        trait_arguments: vec![],
        name: "Item".into(),
        arguments: vec![],
    };
    assert_eq!(resolver.resolve(&ambiguous, &[]), ambiguous);
    let cycle = Type::Associated {
        base: Box::new(Type::named("source::Cycle")),
        trait_name: Some("source::Recursive".into()),
        trait_arguments: vec![],
        name: "Item".into(),
        arguments: vec![],
    };
    assert_eq!(resolver.resolve(&cycle, &[]), cycle);
}
