use rils_frontend::{
    Type, lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

#[test]
fn partial_eq_capabilities_follow_standard_library_declarations() {
    let program =
        parse(lex(include_str!("fixtures/partial_eq_constraints.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let required = Type::named("PartialEq");
    let equal = Type::named("Equal");
    let missing = Type::named("Missing");
    for target in [
        Type::I32,
        Type::Bool,
        Type::String,
        equal.clone(),
        Type::Option(Box::new(equal.clone())),
        Type::Result(Box::new(equal.clone()), Box::new(Type::I32)),
        Type::Named {
            name: "Vec".into(),
            arguments: vec![equal.clone()],
        },
        Type::Tuple(vec![equal.clone(), Type::I32]),
        Type::Array {
            element: Box::new(equal.clone()),
            length: 1,
        },
    ] {
        assert_eq!(
            resolver.trait_obligation(&target, &required),
            TraitObligation::Satisfied,
            "{target}"
        );
    }
    for target in [
        missing.clone(),
        Type::Option(Box::new(missing.clone())),
        Type::Named {
            name: "Vec".into(),
            arguments: vec![missing.clone()],
        },
        Type::Tuple(vec![missing.clone()]),
        Type::Array {
            element: Box::new(missing),
            length: 1,
        },
    ] {
        assert_eq!(
            resolver.trait_obligation(&target, &required),
            TraitObligation::Unsatisfied,
            "{target}"
        );
    }
}
