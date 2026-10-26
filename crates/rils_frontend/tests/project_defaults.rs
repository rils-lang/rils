use rils_frontend::{CompilationSession, ast::Stmt};

#[test]
fn preparing_defaults_is_idempotent_and_preserves_last_valid_source() {
    let mut session = CompilationSession::default();
    let project = session.register_project("defaults");
    let api = session.sources_mut().set_source(
        "api.rils",
        include_str!("fixtures/project_defaults/api.rils"),
    );
    let main = session.sources_mut().set_source(
        "main.rils",
        include_str!("fixtures/project_defaults/main.rils"),
    );
    let api_module = session.project_mut(project).unwrap().register("api", api);
    let main_module = session.project_mut(project).unwrap().register("main", main);
    for (module, source) in [(api_module, api), (main_module, main)] {
        let program = session.sources().parse(source).unwrap();
        session
            .project_syntax_mut(project)
            .unwrap()
            .insert_module(module, program);
    }
    session.prepare_project(project);
    let program = session
        .project_syntax(project)
        .unwrap()
        .module(main_module)
        .unwrap();
    let methods = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl { methods, .. } => Some(&methods[0]),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(methods.len(), 2);
    assert_ne!(methods[0].body.span.source, methods[1].body.span.source);
    assert!(
        methods
            .iter()
            .all(|method| method.definition_module.as_deref() == Some(&["api".to_owned()]))
    );
    let ids = methods
        .iter()
        .map(|method| method.body.span.source)
        .collect::<Vec<_>>();
    session.prepare_project(project);
    let prepared = session
        .project_syntax(project)
        .unwrap()
        .module(main_module)
        .unwrap();
    let repeated = prepared
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl { methods, .. } => Some(methods[0].body.span.source),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, repeated);

    // Simulate an unfinished editor revision while retaining its last valid AST.
    session
        .sources_mut()
        .set_source("api.rils", "pub trait Read { fn read(\"");
    assert!(session.sources().parse(api).is_err());
    let fallback = session.sources().last_valid_parse(api).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(api_module, fallback);
    session.prepare_project(project);
    let analysis = rils_frontend::analyze_project_with_host(
        session.project_syntax(project).unwrap(),
        session.project(project).unwrap().module_graph(),
        &rils_host::HostContract::new(),
    );
    assert!(
        analysis.first_error().is_none(),
        "{:?}",
        analysis.diagnostics
    );
}
