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
    let debug = rils_builtins::NATIVE_DERIVES
        .iter()
        .find(|item| item.name == "Debug")
        .unwrap();
    assert_eq!(eq.field_traits, &["core::cmp::Eq"]);
    assert_eq!(hash.field_traits, &["core::hash::Hash"]);
    assert_eq!(debug.field_traits, &["core::fmt::Debug"]);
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

#[test]
fn debug_derive_checks_cross_module_fields_function_fields_and_trait_identity() {
    for (source, expected) in [
        (
            "struct Leaf { value: i32 } #[derive(Debug)] struct Wrapper { leaf: Leaf }",
            "cannot derive Debug for `Wrapper`",
        ),
        (
            "#[derive(Debug)] enum Choice { Callback(fn() -> i32) }",
            "cannot derive Debug for `Choice`",
        ),
        (
            "mod inner { pub struct Secret { pub value: i32 } } #[derive(Debug)] struct Outer { secret: inner::Secret }",
            "cannot derive Debug for `Outer`",
        ),
        (
            "trait Debug {} struct Hidden { value: i32 } impl Debug for Hidden {} #[derive(Debug)] struct Outer { hidden: Hidden }",
            "cannot derive Debug for `Outer`",
        ),
        (
            "mod fake { pub trait Debug {} pub struct Hidden { pub value: i32 } impl Debug for Hidden {} #[derive(Debug)] pub struct Outer { pub hidden: Hidden } }",
            "cannot derive Debug for `Outer`",
        ),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "expected `{expected}` in diagnostics for `{source}`, got: {:?}",
            analysis.diagnostics
        );
    }

    let generic_source = r#"
        struct NoDebug { value: i32 }
        #[derive(Debug)]
        struct Wrap<T> { inner: T }
    "#;
    let program = parse(lex(generic_source).unwrap()).unwrap();
    let resolver = DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    assert_eq!(
        resolver.trait_obligation(
            &Type::Named {
                name: "Wrap".into(),
                arguments: vec![Type::I32],
            },
            &Type::named("core::fmt::Debug"),
        ),
        TraitObligation::Satisfied
    );
    assert_eq!(
        resolver.trait_obligation(
            &Type::Named {
                name: "Wrap".into(),
                arguments: vec![Type::named("NoDebug")],
            },
            &Type::named("core::fmt::Debug"),
        ),
        TraitObligation::Unsatisfied
    );
}

#[test]
fn clone_default_debug_derives_keep_distinct_method_signatures_and_type_symbol() {
    let source = r#"
        #[derive(Clone, Default, Debug)]
        struct Pair { a: i32, b: string }

        #[derive(Default, Clone, Debug)]
        struct Wrap<T> { value: T }

        let p = Pair::default();
        let q = p.clone();
        let r = Pair::clone(&q);
        let w = Wrap::<i32>::default();
        let w2 = <Wrap<i32> as Default>::default();
        let _text = format!("{:?} {:?}", r, w.clone());
        w2.value
    "#;
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        analysis.diagnostics
    );
    let pair_symbol = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "Pair")
        .expect("Pair struct symbol");
    assert_eq!(pair_symbol.kind, rils_frontend::SymbolKind::Type);
    assert_eq!(pair_symbol.inferred_type, Some(Type::named("Pair")));
}
