use rils_frontend::{
    Type,
    analysis::{SymbolKind, analyze_program},
    lex, parse,
    standard_library::{
        builtin_associated_type, builtin_implements_with, builtin_into_iterator_item_type,
        builtin_iterator_item_type, builtin_member_type,
    },
};

#[test]
fn numeric_names_and_qualified_constants_come_from_primitive_declarations() {
    let source = include_str!("fixtures/numeric_primitive_names.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let names = rils_frontend::types::IntegerType::ALL
        .into_iter()
        .map(|ty| ty.name())
        .chain([
            rils_frontend::types::FloatType::F32.name(),
            rils_frontend::types::FloatType::F64.name(),
        ]);
    for name in names {
        let declaration = rils_builtins::builtin(name).unwrap();
        assert_eq!(declaration.kind, rils_builtins::BuiltinKind::Primitive);
        assert!(
            analysis.symbols.iter().any(|symbol| {
                !symbol.is_definition && symbol.name == name && symbol.kind == SymbolKind::Type
            }),
            "{name}"
        );
    }
}

#[test]
fn native_copy_requirements_use_declared_parameter_positions() {
    let copy = rils_frontend::copy_types::CopyTypes::default();
    let hosts = std::collections::HashSet::new();
    for (ty, expected) in [
        (Type::I32, true),
        (Type::F64, true),
        (Type::String, false),
        (Type::Option(Box::new(Type::I32)), true),
        (Type::Option(Box::new(Type::String)), false),
        (
            Type::Result(Box::new(Type::I32), Box::new(Type::Bool)),
            true,
        ),
        (
            Type::Result(Box::new(Type::String), Box::new(Type::I32)),
            false,
        ),
        (
            Type::Result(Box::new(Type::I32), Box::new(Type::String)),
            false,
        ),
        (
            Type::Named {
                name: "core::result::Result".into(),
                arguments: vec![Type::I32, Type::Bool],
            },
            false,
        ),
        (
            Type::Named {
                name: "Result".into(),
                arguments: vec![Type::I32],
            },
            false,
        ),
        (
            Type::Named {
                name: "Result".into(),
                arguments: vec![Type::I32, Type::Bool, Type::Bool],
            },
            false,
        ),
        (Type::named("Unknown"), false),
    ] {
        assert_eq!(copy.is_copy(&ty, &hosts), expected, "{ty:?}");
    }

    let array = Type::Array {
        element: Box::new(Type::I32),
        length: 2,
    };
    assert!(copy.is_copy(&array, &hosts));
    assert!(!builtin_implements_with(&array, "Copy", |_, _| true));
    assert!(!builtin_implements_with(&array, "Clone", |_, _| true));

    let mut source_types = copy;
    source_types.define("Option".into(), vec!["T".into()], vec![Type::String]);
    assert!(!source_types.is_copy(
        &Type::Named {
            name: "Option".into(),
            arguments: vec![Type::I32],
        },
        &hosts,
    ));
}

#[test]
fn iterator_adapter_returns_keep_the_declared_owned_type() {
    let iterator = Type::Named {
        name: "Range".into(),
        arguments: vec![Type::I32],
    };
    for (name, item) in [
        ("take", Type::I32),
        ("skip", Type::I32),
        ("rev", Type::I32),
        ("map", Type::Variable("U".into())),
        ("filter", Type::I32),
        ("filter_map", Type::Variable("U".into())),
        ("enumerate", Type::Tuple(vec![Type::USIZE, Type::I32])),
    ] {
        let Type::Function { return_type, .. } = builtin_member_type(&iterator, name).unwrap()
        else {
            panic!("expected method signature for {name}");
        };
        assert_eq!(
            *return_type,
            Type::Named {
                name: "Iter".into(),
                arguments: vec![item],
            },
            "{name}",
        );
    }
}

#[test]
fn iterator_identity_requires_a_trait_impl_and_preserves_associated_item() {
    let analysis =
        rils_frontend::analysis::analyze(include_str!("fixtures/builtin_iterator_identity.rils"))
            .unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (name, expected) in [
        ("inherent_result", Type::I32),
        (
            "declared_item",
            Type::Option(Box::new(Type::Tuple(vec![Type::I32, Type::String]))),
        ),
    ] {
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .unwrap();
        assert_eq!(symbol.inferred_type.as_ref(), Some(&expected), "{name}");
    }
    let source = include_str!("fixtures/builtin_iterator_impostor.rils");
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    let symbol = analysis
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "undeclared_iterator")
        .unwrap();
    assert_eq!(symbol.inferred_type, Some(Type::Unknown));
    let offset = source.rfind("into_iter(").unwrap() + "into_iter".len();
    assert!(!matches!(
        analysis
            .typeck_results
            .resolved_call_containing(rils_frontend::SourceId::UNKNOWN, offset),
        Some((_, rils_frontend::ResolvedCall::IteratorIdentity))
    ));
}

#[test]
fn collection_items_follow_exported_signatures_and_associated_types() {
    for name in ["Vec", "VecDeque", "BinaryHeap", "HashSet", "BTreeSet"] {
        let ty = Type::Named {
            name: name.into(),
            arguments: vec![Type::I32],
        };
        assert_eq!(
            builtin_associated_type(&ty, "IntoIterator", "Item"),
            Some(Type::I32),
            "{name}"
        );
        assert_eq!(
            builtin_into_iterator_item_type(&ty),
            Some(Type::I32),
            "{name}"
        );
    }
    for name in ["HashMap", "BTreeMap"] {
        let ty = Type::Named {
            name: name.into(),
            arguments: vec![Type::I32, Type::String],
        };
        let item = Type::Tuple(vec![Type::I32, Type::String]);
        assert_eq!(
            builtin_associated_type(&ty, "IntoIterator", "Item"),
            Some(item.clone()),
            "{name}"
        );
        assert_eq!(builtin_into_iterator_item_type(&ty), Some(item), "{name}");
    }
    for name in ["Range", "Iter"] {
        let ty = Type::Named {
            name: name.into(),
            arguments: vec![Type::I32],
        };
        assert_eq!(
            builtin_associated_type(&ty, "Iterator", "Item"),
            Some(Type::I32),
            "{name}"
        );
        assert_eq!(builtin_iterator_item_type(&ty), Some(Type::I32), "{name}");
    }
    assert_eq!(
        builtin_iterator_item_type(&Type::named("UnknownIterator")),
        None
    );
    assert_eq!(
        builtin_associated_type(&Type::named("Formatter"), "Iterator", "Item"),
        None
    );
}
