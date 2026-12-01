use rils_frontend::{
    Type, analysis::analyze_program, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn source_shadowing_and_resolved_type_identity_are_separate() {
    let program =
        parse(lex(include_str!("fixtures/canonical_native_types.rils")).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let module = [String::from("custom")];
    let native = resolver.resolve(&Type::named("Scores"), &module);
    assert!(
        matches!(&native, Type::Named { name, arguments } if name == "HashMap" && arguments.len() == 2)
    );
    assert_eq!(
        resolver.resolve(&Type::named("HashMap"), &module),
        Type::named("custom::HashMap")
    );
    assert_eq!(resolver.resolve_canonical(&native), native);
    let nested = resolver.associated_owner(
        &Type::Named {
            name: "Nested".into(),
            arguments: vec![Type::named("Scores")],
        },
        &module,
    );
    assert!(
        matches!(&nested, Type::Named { name, arguments } if name == "HashMap" && arguments[1] == native)
    );
    assert_eq!(resolver.resolve_canonical(&nested), nested);
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}
