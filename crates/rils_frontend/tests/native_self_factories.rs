use rils_frontend::{
    Type,
    analysis::analyze_program,
    ast::Stmt,
    lex, parse,
    standard_library::{
        builtin_implements_with, builtin_trait_name, empty_native_constructor_symbol,
        empty_native_self_factory_result_matches, empty_native_self_factory_symbol,
    },
};

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

#[test]
fn mapped_primitive_factories_require_the_exact_canonical_type() {
    for (name, ty) in [
        ("bool", Type::Bool),
        ("char", Type::Char),
        ("()", Type::Unit),
    ] {
        let symbol = empty_native_self_factory_symbol(name, "default").unwrap();
        assert!(empty_native_self_factory_result_matches(symbol, &ty));
        assert!(builtin_implements_with(&ty, "Default", |_, _| false));
        for invalid in [
            named(name, vec![]),
            named(name, vec![Type::Bool]),
            Type::Unknown,
            Type::I32,
            Type::Variable("T".into()),
            Type::Reference {
                mutable: false,
                inner: Box::new(ty.clone()),
            },
        ] {
            assert!(
                !empty_native_self_factory_result_matches(symbol, &invalid),
                "{name}: {invalid:?}"
            );
        }
    }
}

#[test]
fn option_factories_require_a_canonical_complete_sum_type() {
    let symbol = empty_native_self_factory_symbol("Option", "default").unwrap();
    for (ty, valid) in [
        (Type::Option(Box::new(Type::String)), true),
        (
            Type::Option(Box::new(Type::function(vec![], Type::Unit))),
            true,
        ),
        (Type::Option(Box::new(Type::Variable("T".into()))), true),
        (Type::Option(Box::new(Type::Unknown)), false),
        (Type::Unknown, false),
        (named("Option", vec![Type::I32]), false),
        (named("core::option::Option", vec![Type::I32]), false),
        (named("foreign::Option", vec![Type::I32]), false),
        (
            Type::Result(Box::new(Type::I32), Box::new(Type::String)),
            false,
        ),
    ] {
        assert_eq!(
            empty_native_self_factory_result_matches(symbol, &ty),
            valid,
            "{ty}"
        );
    }
    assert!(builtin_implements_with(
        &Type::Option(Box::new(Type::function(vec![], Type::Unit))),
        "Default",
        |_, _| false
    ));
    assert!(!builtin_implements_with(
        &named("Option", vec![Type::I32]),
        "Default",
        |_, _| true
    ));
}

#[test]
fn native_self_factories_are_selected_by_declared_signatures() {
    for (owner, method, valid) in [
        ("Vec", "new", true),
        ("Vec", "default", true),
        ("std::collections::Vec", "default", true),
        ("HashMap", "default", true),
        ("string", "default", true),
        ("Vec", "len", false),
        ("Vec", "clear", false),
        ("Vec", "push", false),
        ("Box", "new", false),
        ("Default", "default", false),
        ("foreign::Vec", "new", false),
        ("foreign::string", "default", false),
    ] {
        assert_eq!(
            empty_native_self_factory_symbol(owner, method).is_some(),
            valid,
            "{owner}::{method}"
        );
    }
    assert_eq!(
        empty_native_constructor_symbol("Vec"),
        empty_native_self_factory_symbol("Vec", "new")
    );
}

#[test]
fn numeric_factory_results_preserve_exact_primitive_owners() {
    let names = [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64",
    ];
    for name in names {
        let symbol = empty_native_self_factory_symbol(name, "default").unwrap();
        let expected = Type::from_primitive_name(name).unwrap();
        assert!(
            empty_native_self_factory_result_matches(symbol, &expected),
            "{name}"
        );
        assert!(
            builtin_implements_with(&expected, "Default", |_, _| false),
            "{name}"
        );
        for other in names {
            let result = Type::from_primitive_name(other).unwrap();
            assert_eq!(
                empty_native_self_factory_result_matches(symbol, &result),
                name == other,
                "{name}::default -> {other}"
            );
        }
        for result in [
            named(name, vec![]),
            named(name, vec![Type::I32]),
            named(&format!("foreign::{name}"), vec![]),
            Type::Unknown,
            Type::Variable("T".into()),
            Type::Reference {
                mutable: false,
                inner: Box::new(expected),
            },
        ] {
            assert!(
                !empty_native_self_factory_result_matches(symbol, &result),
                "{name}::default -> {result:?}"
            );
            assert!(
                !builtin_implements_with(&result, "Default", |_, _| false),
                "{result:?}: a forged primitive must not inherit Default"
            );
        }
        assert!(empty_native_self_factory_symbol(&format!("foreign::{name}"), "default").is_none());
    }
}

#[test]
fn string_factory_results_require_the_canonical_primitive_type() {
    let symbol = empty_native_self_factory_symbol("string", "default").unwrap();
    assert!(builtin_implements_with(&Type::String, "Default", |_, _| {
        false
    }));
    for forged in [named("string", vec![]), named("foreign::string", vec![])] {
        assert!(
            !builtin_implements_with(&forged, "Default", |_, _| false),
            "{forged:?}: a forged primitive must not inherit Default"
        );
    }
    for (result, valid) in [
        (Type::String, true),
        (named("string", vec![]), false),
        (named("string", vec![Type::I32]), false),
        (named("string", vec![Type::Unknown]), false),
        (named("foreign::string", vec![]), false),
        (Type::Variable("T".into()), false),
        (Type::Unknown, false),
        (Type::I32, false),
        (
            Type::Reference {
                mutable: false,
                inner: Box::new(Type::String),
            },
            false,
        ),
    ] {
        assert_eq!(
            empty_native_self_factory_result_matches(symbol, &result),
            valid,
            "string::default -> {result:?}"
        );
    }
    assert!(!empty_native_self_factory_result_matches(
        "foreign::string::default",
        &Type::String,
    ));
}

#[test]
fn string_factory_aliases_infer_the_primitive_result_type() {
    let source = include_str!("fixtures/native_self_factories/string_aliases.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let mut checked = 0;
    for statement in &program.statements {
        let Stmt::Let {
            pattern,
            initializer,
            ..
        } = statement
        else {
            continue;
        };
        let Some((name, ..)) = pattern.simple_binding() else {
            continue;
        };
        assert!(
            analysis
                .typeck_results
                .expression_ids_at(initializer.span())
                .iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&Type::String)),
            "{name}: expected the primitive string type"
        );
        checked += 1;
    }
    assert_eq!(checked, 6);
}

#[test]
fn a_foreign_string_type_cannot_replace_a_string_factory_result() {
    let source = include_str!("fixtures/native_self_factories/string_foreign.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("expects `foreign::string`")
                && diagnostic.message.contains("found `string`")
        }),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn native_self_factory_results_require_exact_owners_and_complete_arguments() {
    for method in ["new", "default"] {
        let symbol = empty_native_self_factory_symbol("Vec", method).unwrap();
        for (result, valid) in [
            (named("Vec", vec![Type::I32]), true),
            (named("std::collections::Vec", vec![Type::I32]), true),
            (named("Vec", vec![Type::Variable("T".into())]), true),
            (named("Vec", vec![Type::Option(Box::new(Type::I32))]), true),
            (named("HashSet", vec![Type::I32]), false),
            (named("foreign::Vec", vec![Type::I32]), false),
            (named("Vec", vec![]), false),
            (named("Vec", vec![Type::I32, Type::Bool]), false),
            (named("Vec", vec![Type::Unknown]), false),
            (
                named("Vec", vec![Type::Option(Box::new(Type::Unknown))]),
                false,
            ),
            (
                Type::Reference {
                    mutable: false,
                    inner: Box::new(named("Vec", vec![Type::I32])),
                },
                false,
            ),
            (
                Type::Array {
                    element: Box::new(Type::I32),
                    length: 0,
                },
                false,
            ),
            (Type::Unknown, false),
        ] {
            assert_eq!(
                empty_native_self_factory_result_matches(symbol, &result),
                valid,
                "Vec::{method} -> {result}"
            );
        }
        let symbol = empty_native_self_factory_symbol("HashMap", method).unwrap();
        for (arguments, valid) in [
            (vec![Type::I32, Type::Bool], true),
            (vec![Type::I32], false),
            (vec![Type::I32, Type::Bool, Type::String], false),
            (vec![Type::I32, Type::Unknown], false),
        ] {
            let result = named("HashMap", arguments);
            assert_eq!(
                empty_native_self_factory_result_matches(symbol, &result),
                valid,
                "HashMap::{method} -> {result}"
            );
        }
    }
}

#[test]
fn builtin_trait_names_require_declared_module_exports() {
    for name in ["Default", "core::default::Default"] {
        assert_eq!(builtin_trait_name(name), Some("Default"));
    }
    for name in ["foreign::Default", "Vec", "core::option::Option"] {
        assert_eq!(builtin_trait_name(name), None, "{name}");
    }
}

#[test]
fn self_factories_retain_contextual_and_declared_generic_result_types() {
    let source = include_str!("fixtures/native_self_factories/contextual.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for statement in &program.statements {
        let Stmt::Let {
            pattern,
            initializer,
            ..
        } = statement
        else {
            continue;
        };
        let Some((name, ..)) = pattern.simple_binding() else {
            continue;
        };
        let expected = match name {
            "entries" => named("HashMap", vec![Type::I32, Type::Bool]),
            _ => named("Vec", vec![Type::I32]),
        };
        assert!(
            analysis
                .typeck_results
                .expression_ids_at(initializer.span())
                .iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected)),
            "{name}: expected {expected}"
        );
    }
}

#[test]
fn unresolved_self_factories_report_the_actual_method_name() {
    let source = include_str!("fixtures/native_self_factories/uninferred.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    for factory in ["Vec::default()", "Vec::new()", "HashMap::default()"] {
        assert!(
            analysis.diagnostics.iter().any(|diagnostic| {
                diagnostic
                    .message
                    .contains("cannot infer the type arguments")
                    && diagnostic.message.contains(factory)
            }),
            "{factory}: {:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn contextual_types_do_not_replace_explicit_factory_arguments() {
    let source = include_str!("fixtures/native_self_factories/mismatched.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.iter().any(|diagnostic| {
            diagnostic.message.contains("bool") && diagnostic.message.contains("i32")
        }),
        "{:?}",
        analysis.diagnostics
    );
    let expected = named("Vec", vec![Type::I32]);
    for statement in &program.statements {
        let Stmt::Let { initializer, .. } = statement else {
            continue;
        };
        assert!(
            analysis
                .typeck_results
                .expression_ids_at(initializer.span())
                .iter()
                .any(|id| analysis.typeck_results.expression_type(*id) == Some(&expected))
        );
    }
}
