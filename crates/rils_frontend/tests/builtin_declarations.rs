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
fn shared_default_registry_covers_every_exported_trait_body() {
    for declaration in rils_builtins::BUILTINS {
        if declaration.kind != rils_builtins::BuiltinKind::Trait {
            continue;
        }
        let Some(source) = declaration.source else {
            continue;
        };
        let parsed =
            rils_frontend::parser::parse_builtin_declarations(lex(source).unwrap()).unwrap();
        for statement in parsed.statements {
            let rils_frontend::ast::Stmt::Trait { methods, .. } = statement else {
                continue;
            };
            for method in methods {
                let registered =
                    rils_frontend::builtin_trait_default(declaration.path, &method.name);
                assert_eq!(
                    registered.is_some(),
                    method.body.is_some(),
                    "{}::{}",
                    declaration.path,
                    method.name
                );
                if let Some(registered) = registered {
                    assert!(std::ptr::eq(
                        registered,
                        rils_frontend::builtin_trait_default(declaration.path, &method.name)
                            .unwrap()
                    ));
                }
            }
        }
    }
}

#[test]
fn default_candidates_preserve_explicit_native_calls_and_trait_identity() {
    use rils_frontend::standard_library::{
        builtin_default_method_for_type, builtin_trait_default_candidates,
    };
    let iterator = Type::Named {
        name: "Iter".into(),
        arguments: vec![Type::I32],
    };
    let (owner, member) = builtin_default_method_for_type(&iterator, "count").unwrap();
    assert_eq!(owner, "Iterator");
    assert_eq!(member.receiver, Some(rils_builtins::ReceiverMode::Owned));
    assert!(builtin_default_method_for_type(&iterator, "next").is_none());
    assert_eq!(
        rils_frontend::standard_library::builtin_receiver_mode(&iterator, "nth"),
        Some(rils_builtins::ReceiverMode::Mutable)
    );
    assert_eq!(
        rils_frontend::standard_library::builtin_receiver_mode(
            &Type::Reference {
                mutable: false,
                inner: Box::new(iterator.clone())
            },
            "nth"
        ),
        Some(rils_builtins::ReceiverMode::Mutable)
    );
    assert!(builtin_default_method_for_type(&Type::I32, "count").is_none());
    assert!(builtin_trait_default_candidates("count", |_| false).is_empty());
    for (owner, name) in [
        ("PartialEq", "ne"),
        ("PartialOrd", "lt"),
        ("PartialOrd", "ge"),
    ] {
        assert!(rils_frontend::builtin_trait_default(owner, name).is_some());
        assert!(builtin_trait_default_candidates(name, |_| true).is_empty());
        assert!(builtin_default_method_for_type(&Type::I32, name).is_none());
    }
    let short = rils_frontend::builtin_default_function_name("Iterator", "count");
    assert_eq!(
        short,
        rils_frontend::builtin_default_function_name("core::iter::Iterator", "count")
    );
    assert!(!short.contains("::"));
    assert_ne!(
        rils_frontend::builtin_default_function_name("Display", "same"),
        rils_frontend::builtin_default_function_name("display", "same")
    );
}

#[test]
fn default_signatures_keep_unresolved_literal_constraints_until_call_selection() {
    let item = Type::IntegerVariable(rils_frontend::Span::default());
    let range = Type::Named {
        name: "Range".into(),
        arguments: vec![item.clone()],
    };
    let Type::Function {
        parameters: Some(parameters),
        return_type,
    } = builtin_member_type(&range, "map")
        .expect("declared signature survives incomplete literal inference")
    else {
        panic!("expected callable default");
    };
    let Type::BoundVariable { name, bounds } = &parameters[0] else {
        panic!("expected declared FnMut bound");
    };
    assert_eq!(name, "F");
    assert_eq!(
        rils_frontend::semantic::callable_contract_signature(&bounds[0]),
        Some(Type::function(vec![item], Type::Variable("U".into())))
    );
    assert_eq!(
        *return_type,
        Type::Named {
            name: "Iter".into(),
            arguments: vec![Type::Variable("U".into())]
        }
    );
}

#[test]
fn source_default_specialization_resolves_associated_and_trait_parameters() {
    let iterator = Type::Named {
        name: "Iter".into(),
        arguments: vec![Type::String],
    };
    let last = rils_frontend::specialize_builtin_trait_default(
        &Type::named("Iterator"),
        &iterator,
        "last",
    )
    .unwrap();
    assert_eq!(last.return_type, Some(Type::Option(Box::new(Type::String))));
    let ne = rils_frontend::specialize_builtin_trait_default(
        &Type::Named {
            name: "core::cmp::PartialEq".into(),
            arguments: vec![Type::I32],
        },
        &Type::I32,
        "ne",
    )
    .unwrap();
    assert_eq!(
        ne.parameters[1].type_annotation,
        Some(Type::Reference {
            mutable: false,
            inner: Box::new(Type::I32)
        })
    );
    assert_eq!(ne.return_type, Some(Type::Bool));
}

#[test]
fn bytecode_default_exports_follow_the_shared_declarations() {
    let mut program = parse(lex("").unwrap()).unwrap();
    rils_frontend::append_bytecode_trait_defaults(&mut program, rils_frontend::SourceId::UNKNOWN);
    let exported = program
        .statements
        .iter()
        .filter_map(|statement| {
            if let rils_frontend::ast::Stmt::Function { name, .. } = statement {
                Some(name.as_str())
            } else {
                None
            }
        })
        .collect::<std::collections::HashSet<_>>();
    let mut expected = std::collections::HashSet::new();
    for declaration in rils_builtins::BUILTINS {
        if declaration.kind != rils_builtins::BuiltinKind::Trait {
            continue;
        }
        for member in declaration.members {
            if member.native_symbol.is_none()
                && rils_frontend::builtin_trait_default(declaration.path, member.name).is_some()
            {
                expected.insert(rils_frontend::builtin_default_function_name(
                    declaration.path,
                    member.name,
                ));
            }
        }
    }
    assert_eq!(exported, expected.iter().map(String::as_str).collect());
}

#[test]
fn exported_defaults_resolve_all_call_forms_by_trait_identity() {
    let source = include_str!("fixtures/builtin_trait_default_calls.rils");
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for call in [".count()", "Iterator::count(", "Sequence>::count("] {
        let offset = source.find(call).unwrap() + call.len() - 1;
        assert!(
            matches!(
                analysis
                    .typeck_results
                    .resolved_call_containing(rils_frontend::SourceId::UNKNOWN, offset),
                Some((
                    _,
                    rils_frontend::ResolvedCall::TraitDefault {
                        trait_name: "Iterator",
                        method: "count",
                        ..
                    }
                ))
            ),
            "{call}"
        );
    }
}

#[test]
fn qualified_collection_conversion_uses_the_declared_output_type() {
    let source = include_str!("fixtures/qualified_collection_iteration.rils");
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (name, expected) in [
        (
            "iterator",
            Type::Named {
                name: "Iter".into(),
                arguments: vec![Type::I32],
            },
        ),
        ("first", Type::Option(Box::new(Type::I32))),
    ] {
        let symbol = analysis
            .symbols
            .iter()
            .find(|symbol| symbol.is_definition && symbol.name == name)
            .unwrap();
        assert_eq!(symbol.inferred_type.as_ref(), Some(&expected), "{name}");
    }
}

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
fn declared_iterator_impl_requires_a_trait_impl_and_preserves_associated_item() {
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
        Some((_, rils_frontend::ResolvedCall::BuiltinImpl { .. }))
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
