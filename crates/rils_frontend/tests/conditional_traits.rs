use rils_frontend::{
    Type, lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

fn holder(inner: Type) -> Type {
    Type::Named {
        name: "declarations::Holder".into(),
        arguments: vec![inner],
    }
}

#[test]
fn conditional_obligations_preserve_arguments_aliases_and_recursive_requirements() {
    let program = parse(lex(include_str!("fixtures/conditional_traits.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let convert = |argument| Type::Named {
        name: "declarations::Convert".into(),
        arguments: vec![argument],
    };
    for (target, required, expected) in [
        (
            holder(Type::I32),
            Type::named("declarations::Child"),
            TraitObligation::Satisfied,
        ),
        (
            holder(Type::named("declarations::Missing")),
            Type::named("declarations::Child"),
            TraitObligation::Unsatisfied,
        ),
        (
            Type::named("declarations::Cyclic"),
            Type::named("declarations::Left"),
            TraitObligation::Recursive,
        ),
        (
            holder(Type::I32),
            Type::named("Imported"),
            TraitObligation::Satisfied,
        ),
        (
            holder(Type::named("declarations::Missing")),
            Type::named("Imported"),
            TraitObligation::Unsatisfied,
        ),
        (
            holder(holder(Type::I32)),
            convert(Type::Bool),
            TraitObligation::Satisfied,
        ),
        (
            holder(holder(Type::I32)),
            convert(Type::I32),
            TraitObligation::Unsatisfied,
        ),
        (
            holder(holder(Type::named("declarations::Missing"))),
            convert(Type::Bool),
            TraitObligation::Unsatisfied,
        ),
        (
            holder(holder(Type::named("declarations::Missing"))),
            Type::named("declarations::Cycle"),
            TraitObligation::Satisfied,
        ),
        (
            holder(Type::I32),
            Type::named("declarations::Cycle"),
            TraitObligation::Unsatisfied,
        ),
    ] {
        assert_eq!(
            resolver.trait_obligation(&target, &required),
            expected,
            "{target}: {required}"
        );
    }
}

#[test]
fn failed_conditions_do_not_resolve_associated_types() {
    let program =
        parse(lex(include_str!("fixtures/conditional_projection.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for item in [Type::I32, Type::named("Missing")] {
        let projection = Type::Associated {
            base: Box::new(Type::Named {
                name: "Holder".into(),
                arguments: vec![item.clone()],
            }),
            trait_name: Some("Source".into()),
            trait_arguments: vec![],
            name: "Item".into(),
            arguments: vec![],
        };
        let expected = if item == Type::I32 {
            item
        } else {
            projection.clone()
        };
        assert_eq!(resolver.resolve(&projection, &[]), expected);
    }
}

#[test]
fn overlapping_candidates_and_unbounded_recursion_do_not_succeed() {
    let program = parse(lex(include_str!("fixtures/conditional_overlap.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let target = Type::Named {
        name: "Holder".into(),
        arguments: vec![Type::I32],
    };
    assert_eq!(
        resolver.trait_obligation(&target, &Type::named("Tagged")),
        TraitObligation::Ambiguous
    );

    let program = parse(lex(include_str!("fixtures/conditional_traits.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let mut target = Type::named("declarations::Missing");
    for _ in 0..80 {
        target = holder(target);
    }
    assert_eq!(
        resolver.trait_obligation(&target, &Type::named("declarations::Cycle")),
        TraitObligation::Recursive
    );
}
