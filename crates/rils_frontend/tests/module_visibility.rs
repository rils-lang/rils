use rils_frontend::{ModuleGraph, ProjectSyntax, SourceDatabase, analyze_project_with_host};

#[test]
fn named_field_visibility_is_limited_to_struct_fields() {
    for (source, message) in [
        (
            "enum Status { Ready { pub count: i32 } }",
            "inherit the enum's visibility",
        ),
        (
            "struct Packet { pub(elsewhere) count: i32 }",
            "unknown visibility scope",
        ),
        (
            "struct Packet { pub(crate count: i32 }",
            "expected closing delimiter",
        ),
    ] {
        let error = rils_frontend::parse(rils_frontend::lex(source).unwrap()).unwrap_err();
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}

#[test]
fn completion_and_navigation_respect_module_let_scope() {
    let source = include_str!("fixtures/module_visibility/let_scopes.rils");
    let program = rils_frontend::parse(rils_frontend::lex(source).unwrap()).unwrap();
    let analysis = rils_frontend::analysis::analyze_program(&program);
    assert!(
        analysis.first_error().is_none(),
        "{:?}",
        analysis.diagnostics
    );
    let visible = |offset| analysis.visible_names(rils_frontend::SourceId::UNKNOWN, offset);
    let before = visible(source.find("= helper()").unwrap());
    assert!(before.iter().any(|name| name.name == "helper"));
    assert!(!before.iter().any(|name| name.name == "counter"));
    assert!(!before.iter().any(|name| name.name == "local_alias"));
    for (occurrence, definition) in [
        ("{ counter }", "counter = 10"),
        ("let after = counter", "counter = 20"),
        ("i32 { counter }\n    fn check", "counter: i32"),
    ] {
        let start = source.find(occurrence).unwrap() + occurrence.find("counter").unwrap();
        let expected = source.find(definition).unwrap();
        let name = visible(start)
            .into_iter()
            .find(|name| name.name == "counter")
            .unwrap();
        assert_eq!(name.definition_span.unwrap().start, expected);
        let reference = analysis
            .symbols
            .iter()
            .find(|s| !s.is_definition && s.span.start == start && s.name == "counter")
            .unwrap();
        assert_eq!(reference.definition_span.unwrap().start, expected);
    }
}

#[test]
fn private_function_diagnostics_keep_the_calling_files_source_identity() {
    let mut sources = SourceDatabase::default();
    let mut modules = ModuleGraph::default();
    let mut syntax = ProjectSyntax::default();
    let mut ids = Vec::new();
    for (name, source) in [
        ("api", include_str!("fixtures/module_visibility/api.rils")),
        (
            "consumer",
            include_str!("fixtures/module_visibility/consumer.rils"),
        ),
    ] {
        let id = sources.set_source(format!("{name}.rils"), source);
        let module = modules.register(name, id);
        syntax.insert_module(module, sources.parse(id).unwrap());
        ids.push(id);
    }
    let analysis = analyze_project_with_host(&syntax, &modules, &rils_host::HostContract::new());
    let diagnostics = &analysis.visibility_diagnostics;
    assert_eq!(diagnostics.len(), 2, "{:?}", analysis.diagnostics);
    let source = include_str!("fixtures/module_visibility/consumer.rils");
    for (diagnostic, spelling) in diagnostics
        .iter()
        .zip(["crate::api::hidden", "crate::api::generic::<i32>"])
    {
        assert_eq!(diagnostic.span.source, ids[1]);
        assert_eq!(
            &source[diagnostic.span.start..diagnostic.span.end],
            spelling
        );
        assert!(diagnostic.message.contains("private"), "{diagnostic:?}");
    }
}

#[test]
fn private_glob_candidates_do_not_replace_lexical_values_or_local_functions() {
    let source = include_str!("fixtures/module_visibility/shadowing.rils");
    let program = rils_frontend::parse(rils_frontend::lex(source).unwrap()).unwrap();
    let analysis = rils_frontend::analysis::analyze_program(&program);
    assert!(
        analysis.first_error().is_none(),
        "{:?}",
        analysis.diagnostics
    );
}

#[test]
fn constant_completion_and_navigation_include_forward_data_declarations() {
    let source = "fn read() -> i32 { COUNT } const COUNT: i32 = 42;";
    let analysis = rils_frontend::analysis::analyze(source).unwrap();
    assert!(
        analysis.first_error().is_none(),
        "{:?}",
        analysis.diagnostics
    );
    let occurrence = source.find("COUNT").unwrap();
    let declaration = source.rfind("COUNT").unwrap();
    let names = analysis.visible_names(rils_frontend::SourceId::UNKNOWN, occurrence);
    let visible = names.iter().find(|name| name.name == "COUNT").unwrap();
    assert_eq!(visible.definition_span.unwrap().start, declaration);
    assert_eq!(visible.detail.as_deref(), Some("const COUNT: i32"));
    let reference = analysis
        .symbols
        .iter()
        .find(|s| s.span.start == occurrence && !s.is_definition)
        .unwrap();
    assert_eq!(reference.definition_span.unwrap().start, declaration);
}
