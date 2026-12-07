use std::collections::HashMap;

use rils_frontend::{Type, analysis::analyze_program, check_shared_projection, lex, parse};

#[test]
fn deferred_projection_retains_source_body_and_expression_identity() {
    let source = include_str!("fixtures/shared_reference_extraction/generic_projection.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );

    let function = analysis
        .def_map
        .definitions()
        .find(|item| item.name == "read")
        .unwrap();
    let body = analysis.def_map.body(function.id).unwrap();
    let constraints = &analysis.generic_shared_projections[&body];
    assert_eq!(constraints.len(), 1);
    let projection = &constraints[0];
    assert!(
        analysis
            .typeck_results
            .expression_type(projection.expression)
            .is_some()
    );
    assert_eq!(
        &source[projection.span.start..projection.span.end],
        "input.0"
    );

    let declarations =
        rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let mut bindings = HashMap::from([("T".to_owned(), Type::I32)]);
    assert!(check_shared_projection(&declarations, projection, &bindings).is_none());
    bindings.insert(
        "T".to_owned(),
        Type::Reference {
            mutable: true,
            inner: Box::new(Type::I32),
        },
    );
    let diagnostic = check_shared_projection(&declarations, projection, &bindings).unwrap();
    assert_eq!(diagnostic.span, projection.span);
    assert!(
        diagnostic
            .message
            .contains("cannot extract a mutable reference")
    );
}

#[test]
fn generic_methods_and_local_generic_functions_record_deferred_shared_projections() {
    let source = r#"
        struct Holder<T> { value: T }

        trait Peek<T> {
            fn peek(&self) -> T;
        }

        impl<T: Copy> Holder<T> {
            fn read(&self) -> T {
                self.value
            }

            fn extract<U: Copy>(&self, input: &(U,)) -> U {
                input.0
            }
        }

        impl<T: Copy> Peek<T> for Holder<T> {
            fn peek(&self) -> T {
                self.value
            }
        }

        fn outer() {
            fn local_read<T: Copy>(input: &(T,)) -> T {
                input.0
            }
        }
    "#;
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let declarations =
        rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], &program)]);

    for (name, param, snippet) in [
        ("read", "T", "self.value"),
        ("extract", "U", "input.0"),
        ("peek", "T", "self.value"),
        ("local_read", "T", "input.0"),
    ] {
        let def = analysis
            .def_map
            .definitions()
            .find(|item| item.name == name && analysis.def_map.body(item.id).is_some())
            .unwrap_or_else(|| panic!("missing definition with body `{name}`"));
        let body = analysis.def_map.body(def.id).unwrap();
        let constraints = analysis
            .generic_shared_projections
            .get(&body)
            .unwrap_or_else(|| panic!("missing shared projection constraints for `{name}`"));
        assert_eq!(constraints.len(), 1, "{name}: {constraints:?}");
        let projection = &constraints[0];
        assert_eq!(&source[projection.span.start..projection.span.end], snippet);

        // Safe concrete instantiation succeeds.
        let ok_bindings = HashMap::from([(param.to_owned(), Type::I32)]);
        assert!(check_shared_projection(&declarations, projection, &ok_bindings).is_none());

        // Direct mutable reference and standard containers holding `&mut` are rejected.
        for bad in [
            Type::Reference {
                mutable: true,
                inner: Box::new(Type::I32),
            },
            Type::Named {
                name: "Vec".into(),
                arguments: vec![Type::Reference {
                    mutable: true,
                    inner: Box::new(Type::I32),
                }],
            },
            Type::Named {
                name: "Box".into(),
                arguments: vec![Type::Reference {
                    mutable: true,
                    inner: Box::new(Type::I32),
                }],
            },
        ] {
            let bad_bindings = HashMap::from([(param.to_owned(), bad.clone())]);
            let diagnostic = check_shared_projection(&declarations, projection, &bad_bindings)
                .unwrap_or_else(|| panic!("expected error for `{name}` with `{bad}`"));
            assert!(
                diagnostic
                    .message
                    .contains("cannot extract a mutable reference"),
                "{name} ({bad}): {diagnostic:?}"
            );
        }

        // Unresolved types are rejected statically instead of silently skipped.
        for unresolved in [
            Type::Unknown,
            Type::Variable("Unbound".into()),
            Type::named("MissingType"),
            Type::Associated {
                base: Box::new(Type::Variable("X".into())),
                trait_name: Some("Peek".into()),
                trait_arguments: Vec::new(),
                name: "Item".into(),
                arguments: Vec::new(),
            },
        ] {
            let unresolved_bindings = HashMap::from([(param.to_owned(), unresolved.clone())]);
            let diagnostic =
                check_shared_projection(&declarations, projection, &unresolved_bindings)
                    .unwrap_or_else(|| {
                        panic!("expected unresolved diagnostic for `{name}` with `{unresolved}`")
                    });
            assert!(
                diagnostic
                    .message
                    .contains("cannot verify shared reference permissions for unresolved type"),
                "{name} ({unresolved}): {diagnostic:?}"
            );
        }
    }
}

#[test]
fn unresolved_receiver_step_rejects_mutable_reference_value() {
    let source = "fn read<T: Copy>(input: &(T,)) -> T { input.0 }";
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let declarations =
        rils_frontend::semantic::DeclarationTypeResolver::from_programs([(&[][..], &program)]);
    let def = analysis
        .def_map
        .definitions()
        .find(|item| item.name == "read")
        .unwrap();
    let body = analysis.def_map.body(def.id).unwrap();
    let mut constraint = analysis.generic_shared_projections[&body][0].clone();
    constraint.access =
        rils_frontend::SharedAccess::Projection(vec![rils_frontend::SharedProjectionStep {
            object_type: Type::Unknown,
            explicit_dereference: false,
        }]);
    let bindings = HashMap::from([(
        "T".to_owned(),
        Type::Reference {
            mutable: true,
            inner: Box::new(Type::I32),
        },
    )]);
    let diagnostic = check_shared_projection(&declarations, &constraint, &bindings)
        .expect("unresolved receiver step must reject mutable reference extraction");
    assert!(
        diagnostic
            .message
            .contains("cannot verify shared reference permissions through an unresolved receiver"),
        "{diagnostic:?}"
    );
}
