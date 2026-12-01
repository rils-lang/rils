use rils_frontend::{Type, lex, parse, semantic::DeclarationTypeResolver};

#[test]
fn inherited_queries_preserve_identity_and_terminate_on_cycles() {
    let program = parse(lex(include_str!("fixtures/inherited_members.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let target = Type::Variable("T".into());
    for (bounds, member, owners) in [
        (vec!["Imported", "api::Left"], "read", vec!["api::Root"]),
        (vec!["Imported", "Root"], "read", vec!["Root", "api::Root"]),
        (vec!["api::CycleA"], "b", vec!["api::CycleB"]),
        (vec!["api::CycleB"], "a", vec!["api::CycleA"]),
        (vec!["api::CycleB"], "missing", vec![]),
        (vec!["Copy", "Clone"], "clone", vec!["Clone"]),
    ] {
        let bounds = bounds
            .iter()
            .map(|bound| resolver.resolve(&Type::named(*bound), &[]))
            .collect::<Vec<_>>();
        let candidates = resolver.bound_member_candidates(&bounds, &target, member);
        assert_eq!(
            candidates
                .iter()
                .map(|(owner, _)| owner.to_string())
                .collect::<Vec<_>>(),
            owners
        );
    }
    let ty = Type::Associated {
        base: Box::new(target),
        trait_name: None,
        trait_arguments: vec![],
        name: "Item".into(),
        arguments: vec![],
    };
    let qualified = resolver.qualify_projections(
        &ty,
        &std::collections::HashMap::from([("T".into(), vec![Type::named("Imported")])]),
        &[],
    );
    assert!(
        matches!(qualified, Type::Associated { trait_name: Some(owner), .. } if owner == "api::Root")
    );
}
