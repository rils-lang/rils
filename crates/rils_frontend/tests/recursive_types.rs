use rils_frontend::{analysis::analyze_program, ast::Stmt, lex, parse};

#[test]
fn source_type_names_do_not_grant_heap_indirection() {
    let source = include_str!("fixtures/recursive_types/shadowed_containers.rils");
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let Stmt::Module {
        statements: Some(statements),
        ..
    } = &program.statements[0]
    else {
        panic!("expected the application module");
    };
    for statement in statements {
        let Stmt::Struct { name, fields, .. } = statement else {
            panic!("expected a struct declaration");
        };
        assert!(
            analysis.diagnostics.iter().any(|diagnostic| {
                diagnostic.span == fields[0].span
                    && diagnostic.message.contains("infinite inline size")
            }),
            "{name} must retain its inline recursion check: {:?}",
            analysis.diagnostics,
        );
    }
    assert_eq!(analysis.diagnostics.len(), statements.len());
}

#[test]
fn native_containers_remain_valid_recursive_boundaries() {
    for source in [
        include_str!("fixtures/recursive_types/native_containers.rils"),
        include_str!("fixtures/recursive_types/coexisting_box.rils"),
    ] {
        let program = parse(lex(source).unwrap()).unwrap();
        let analysis = analyze_program(&program);
        assert!(
            analysis.diagnostics.is_empty(),
            "{:?}",
            analysis.diagnostics
        );
    }
}

fn assert_recursive_fields(source: &str, expected: &[&str]) {
    let program = parse(lex(source).unwrap()).unwrap();
    let analysis = analyze_program(&program);
    let mut actual = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert!(
                diagnostic.message.contains("infinite inline size"),
                "{diagnostic:?}"
            );
            (diagnostic.span.start, diagnostic.span.end)
        })
        .collect::<Vec<_>>();
    actual.sort_unstable();
    let mut expected = expected
        .iter()
        .map(|field| {
            let start = source.find(field).unwrap();
            let name = field.split_once(':').unwrap().0;
            (start, start + name.len())
        })
        .collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn local_box_cycles_do_not_reach_the_standard_library_box() {
    assert_recursive_fields(
        include_str!("fixtures/recursive_types/coexisting_box_cycle.rils"),
        &["inner: Node", "next: Option<Box>"],
    );
}

#[test]
fn same_named_types_in_other_modules_do_not_replace_recursive_declarations() {
    assert_recursive_fields(
        include_str!("fixtures/recursive_types/same_named_modules.rils"),
        &["next: Option<Node>"],
    );
}

#[test]
fn cross_module_cycles_keep_each_field_source_span() {
    assert_recursive_fields(
        include_str!("fixtures/recursive_types/cross_module_cycle.rils"),
        &["next: Option<RightNode>", "previous: Option<LeftNode>"],
    );
}

#[test]
fn generic_parameters_are_followed_only_when_needed_for_inline_size() {
    assert_recursive_fields(
        include_str!("fixtures/recursive_types/generic_inline.rils"),
        &[
            "wrapped: Forward",
            "next: Growing",
            "items: [Wrap",
            "result: Result",
        ],
    );
    let source = include_str!("fixtures/recursive_types/finite_generics.rils");
    let analysis = analyze_program(&parse(lex(source).unwrap()).unwrap());
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn direct_and_array_recursion_still_fail() {
    assert_recursive_fields(
        include_str!("fixtures/recursive_types/inline_arrays.rils"),
        &["next: Option", "children: [ArrayNode"],
    );
}

#[test]
fn enums_include_all_tuple_and_record_variant_fields() {
    let source = include_str!("fixtures/recursive_types/enum_inline.rils");
    let analysis = analyze_program(&parse(lex(source).unwrap()).unwrap());
    for label in ["Next.0", "Next.node", "payload", "next"] {
        assert!(
            analysis.diagnostics.iter().any(|diagnostic| diagnostic
                .message
                .contains(&format!("recursive field `{label}`"))),
            "{label}: {:?}",
            analysis.diagnostics
        );
    }
    assert_eq!(analysis.diagnostics.len(), 6, "{:?}", analysis.diagnostics);
    assert!(
        analysis
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.message.contains("infinite inline size"))
    );
}

#[test]
fn project_cycles_follow_generic_aliases_and_keep_original_source_ids() {
    use rils_frontend::{ModuleGraph, ProjectSyntax, SourceDatabase, analyze_project_with_host};
    let mut sources = SourceDatabase::default();
    let mut modules = ModuleGraph::default();
    let mut syntax = ProjectSyntax::default();
    let mut expected = Vec::new();
    for (name, source, field) in [
        (
            "left",
            include_str!("fixtures/recursive_types/project_left.rils"),
            "next:",
        ),
        (
            "right",
            include_str!("fixtures/recursive_types/project_right.rils"),
            "Next(",
        ),
    ] {
        let id = sources.set_source(format!("{name}.rils"), source);
        let module = modules.register(name, id);
        syntax.insert_module(module, sources.parse(id).unwrap());
        expected.push((id, source.find(field).unwrap()));
    }
    let analysis = analyze_project_with_host(&syntax, &modules, &rils_host::HostContract::new());
    let actual = analysis
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert!(
                diagnostic.message.contains("infinite inline size"),
                "{diagnostic:?}"
            );
            (diagnostic.span.source, diagnostic.span.start)
        })
        .collect::<Vec<_>>();
    assert_eq!(actual.len(), expected.len(), "{:?}", analysis.diagnostics);
    for location in expected {
        assert!(actual.contains(&location), "{actual:?}");
    }
}
