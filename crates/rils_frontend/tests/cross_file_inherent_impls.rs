use rils_frontend::{CompilationSession, ProjectId, SourceId, Span, SymbolKind};
use rils_host::HostContract;

fn install_module(
    session: &mut CompilationSession,
    project: ProjectId,
    name: &str,
    text: &str,
) -> SourceId {
    let source = session
        .sources_mut()
        .set_source(format!("{name}.rils"), text);
    let module = session.project_mut(project).unwrap().register(name, source);
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module, program);
    source
}

fn find_span(source: SourceId, text: &str, needle: &str, target: &str) -> Span {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"));
    let rel = needle
        .rfind(target)
        .unwrap_or_else(|| panic!("missing `{target}` in `{needle}`"));
    Span::in_source(source, offset + rel, offset + rel + target.len())
}

#[test]
fn cross_file_inherent_methods_resolve_types_definitions_and_hovers() {
    let mut session = CompilationSession::default();
    let project = session.register_project("cross_file_inherent");
    let models_text = include_str!("fixtures/cross_file_inherent_impls/models.rils");
    let app_text = include_str!("fixtures/cross_file_inherent_impls/app.rils");
    let models = install_module(&mut session, project, "models", models_text);
    let app = install_module(&mut session, project, "app", app_text);
    let host = HostContract::new();

    let snapshot = session.analyze_project_cached(project, &host).unwrap();
    assert!(
        snapshot.analysis().first_error().is_none(),
        "unexpected diagnostics: {:?}",
        snapshot.analysis().diagnostics
    );

    let app_doc = snapshot.document(app).unwrap();
    let counter_new_def = find_span(models, models_text, "fn new(value: i32)", "new");
    let counter_score_def = find_span(models, models_text, "fn score(&self)", "score");
    let boxed_new_def = find_span(models, models_text, "fn new(inner: T)", "new");

    // 1. Imported associated constructor `Counter::new`
    let short_new = find_span(app, app_text, "Counter::new(4)", "new");
    let short_new_sym = app_doc
        .symbols
        .iter()
        .find(|s| s.span == short_new && s.kind == SymbolKind::Method)
        .expect("Counter::new method symbol");
    assert_eq!(short_new_sym.definition_span, Some(counter_new_def));

    // 2. Fully qualified associated constructor `crate::models::Counter::new`
    let qual_new = find_span(app, app_text, "crate::models::Counter::new(5)", "new");
    let qual_new_sym = app_doc
        .symbols
        .iter()
        .find(|s| s.span == qual_new && s.kind == SymbolKind::Method)
        .expect("crate::models::Counter::new method symbol");
    assert_eq!(qual_new_sym.definition_span, Some(counter_new_def));

    // 3. Generic associated constructor with omitted owner arg `Boxed::new`
    let boxed_new = find_span(app, app_text, "Boxed::new(", "new");
    let boxed_new_sym = app_doc
        .symbols
        .iter()
        .find(|s| s.span == boxed_new && s.kind == SymbolKind::Method)
        .expect("Boxed::new method symbol");
    assert_eq!(boxed_new_sym.definition_span, Some(boxed_new_def));

    // 4. Cross-file instance method `c.score()` has definition & hover
    let call_score = find_span(app, app_text, "c.score()", "score");
    let score_hover = app_doc
        .selected_method(call_score)
        .expect("selected method for c.score()");
    assert_eq!(score_hover.definition, Some(counter_score_def));
    assert!(
        score_hover.hover.detail.contains("fn score(&self) -> i32"),
        "{:?}",
        score_hover.hover
    );
}
