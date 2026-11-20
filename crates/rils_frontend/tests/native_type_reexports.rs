use rils_frontend::{
    Type, analysis::analyze_program, exports, lex, parse, semantic::DeclarationTypeResolver,
};

#[test]
fn native_type_reexports_keep_catalog_identity_and_normalized_types() {
    let program = parse(lex(include_str!("fixtures/native_type_reexports.rils")).unwrap()).unwrap();
    let mut table = exports::ExportTable::new();
    exports::collect_exports(&program, &[], None, &mut table);
    exports::extend_external_declarations(&mut table, &Default::default(), &Default::default());
    assert!(exports::resolve_reexports(&mut table, [(&[][..], &program)]).is_empty());
    for (alias, canonical) in [
        ("Items", "Vec"),
        ("Maybe", "Option"),
        ("Duplicable", "Clone"),
    ] {
        let export = exports::resolve_export(&table, &[], &["relay".into(), alias.into()]).unwrap();
        assert_eq!(export.canonical_path, canonical);
        assert!(export.span.is_none());
        assert!(export.definition_id.is_none());
    }
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    for (name, expected) in [
        (
            "relay::Items",
            Type::Named {
                name: "Vec".into(),
                arguments: vec![Type::I32],
            },
        ),
        ("relay::Maybe", Type::Option(Box::new(Type::I32))),
        (
            "Vec",
            Type::Named {
                name: "crate::Vec".into(),
                arguments: vec![Type::I32],
            },
        ),
    ] {
        assert_eq!(
            resolver.resolve(
                &Type::Named {
                    name: name.into(),
                    arguments: vec![Type::I32]
                },
                &[]
            ),
            expected
        );
    }
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn native_type_reexports_do_not_replace_source_declarations() {
    let program =
        parse(lex(include_str!("fixtures/native_type_reexports_shadow.rils")).unwrap()).unwrap();
    let mut table = exports::ExportTable::new();
    exports::collect_exports(&program, &[], None, &mut table);
    let path = ["core".into(), "collections".into(), "Vec".into()];
    let original = exports::resolve_export(&table, &[], &path).unwrap().clone();
    exports::extend_external_declarations(&mut table, &Default::default(), &Default::default());
    let after = exports::resolve_export(&table, &[], &path).unwrap();
    assert_eq!(after.span, original.span);
    assert_eq!(after.canonical_path, original.canonical_path);
    assert!(after.span.is_some());
}
