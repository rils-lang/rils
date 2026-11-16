use rils_frontend::{ModuleGraph, ProjectSyntax, SourceDatabase, analyze_project_with_host};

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
