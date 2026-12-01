use rils_frontend::{Type, lex, parse, semantic::DeclarationTypeResolver};

#[test]
fn trait_receiver_fallback_requires_a_nongeneric_receiver_method() {
    let source = include_str!("fixtures/trait_receiver_dispatch/declarations.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let declarations = DeclarationTypeResolver::from_programs([(&[][..], &program)]);

    assert!(declarations.is_nongeneric_trait_receiver(&Type::named("Inspect"), "inspect"));
    assert!(!declarations.is_nongeneric_trait_receiver(&Type::named("Inspect"), "make"));
    assert!(!declarations.is_nongeneric_trait_receiver(&Type::named("Rel"), "relates"));
    assert!(!declarations.is_nongeneric_trait_receiver(&Type::named("nested::Clone"), "clone"));
    assert!(declarations.is_nongeneric_trait_receiver(&Type::named("core::clone::Clone"), "clone"));
    assert!(!declarations.is_nongeneric_trait_receiver(&Type::named("core::cmp::PartialEq"), "eq"));
}
