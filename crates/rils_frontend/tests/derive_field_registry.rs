use rils_frontend::{
    Type,
    analysis::analyze_program,
    lex, parse,
    semantic::{DeclarationTypeResolver, TraitObligation},
};

#[test]
fn registered_field_constraints_resolve_to_declared_standard_traits() {
    for definition in rils_builtins::NATIVE_DERIVES {
        for required in definition.field_traits {
            let trait_name = rils_frontend::standard_library::builtin_trait_name(required)
                .unwrap_or_else(|| {
                    panic!("{} has unknown field trait {required}", definition.name)
                });
            assert!(rils_builtins::builtin(trait_name).is_some());
        }
    }
    let eq = rils_builtins::NATIVE_DERIVES
        .iter()
        .find(|item| item.name == "Eq")
        .unwrap();
    let hash = rils_builtins::NATIVE_DERIVES
        .iter()
        .find(|item| item.name == "Hash")
        .unwrap();
    assert_eq!(eq.field_traits, &["core::cmp::Eq"]);
    assert_eq!(hash.field_traits, &["core::hash::Hash"]);
}

#[test]
fn invalid_derived_fields_do_not_grant_trait_obligations() {
    let source = include_str!("fixtures/derive_field_registry.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    assert_eq!(
        resolver.trait_obligation(&Type::named("Outer"), &Type::named("Hash")),
        TraitObligation::Unsatisfied
    );
    let analysis = analyze_program(&program);
    assert!(
        analysis
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("cannot derive Hash"))
    );
}
