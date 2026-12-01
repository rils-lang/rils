use rils_frontend::{
    Type, analysis::analyze_program, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn generic_type_defaults_keep_declaration_identity_and_prior_arguments() {
    let program = parse(
        lex(include_str!(
            "fixtures/generic_type_defaults/declarations.rils"
        ))
        .unwrap(),
    )
    .unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for (name, arguments, expected) in [
        ("api::Projected", vec![], "api::Projected<i32, bool>"),
        ("api::Pair", vec![], "api::Pair<api::Item, Vec<api::Item>>"),
        ("api::Pair", vec![Type::I32], "api::Pair<i32, Vec<i32>>"),
        ("api::Choice", vec![], "api::Choice<api::Item, bool>"),
        (
            "consumer::Local",
            vec![],
            "api::Pair<api::Item, Vec<api::Item>>",
        ),
    ] {
        assert_eq!(
            resolver
                .resolve(
                    &Type::Named {
                        name: name.into(),
                        arguments
                    },
                    &[]
                )
                .to_string(),
            expected
        );
    }
    assert_eq!(
        resolver
            .trait_instance(&Type::Bool, &Type::named("api::Pick"))
            .unwrap()
            .to_string(),
        "api::Pick<api::Item>"
    );
}

#[test]
fn generic_type_defaults_validate_unused_declarations_and_applications() {
    for (source, message) in [
        (
            include_str!("fixtures/generic_type_defaults/cycle.rils"),
            "recursive generic default",
        ),
        (
            include_str!("fixtures/generic_type_defaults/arity.rils"),
            "expects 1..=2 type arguments",
        ),
        (
            include_str!("fixtures/generic_type_defaults/bounds.rils"),
            "does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/alias_bound.rils"),
            "type `bool` does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/nested_alias_bound.rils"),
            "type `bool` does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/projected_bound.rils"),
            "type `bool` does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/constructor_bound.rils"),
            "type `bool` does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/dependent_bound.rils"),
            "type `bool` does not implement required trait `Mark`",
        ),
        (
            include_str!("fixtures/generic_type_defaults/constructor_arity.rils"),
            "expects 0..=1 type arguments",
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .generic_type_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(message)),
            "{message}: {:?}",
            analysis.diagnostics
        );
    }
}
