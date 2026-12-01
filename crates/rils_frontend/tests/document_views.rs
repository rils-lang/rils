use rils_frontend::{
    CompilationSession, ProjectId, SourceId, Span, SymbolKind, semantic::ResolvedCall,
};
use rils_host::HostContract;

fn module(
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

#[test]
fn document_views_keep_final_calls_types_fields_and_foreign_targets() {
    let mut session = CompilationSession::default();
    let project = session.register_project("views");
    let library = module(
        &mut session,
        project,
        "library",
        include_str!("fixtures/document_views/library.rils"),
    );
    let text = include_str!("fixtures/document_views/app.rils");
    let app = module(&mut session, project, "app", text);
    let host = HostContract::new();
    let snapshot = session.analyze_project_cached(project, &host).unwrap();
    assert!(
        snapshot.analysis().first_error().is_none(),
        "{:?}",
        snapshot.analysis().diagnostics
    );
    let document = snapshot.document(app).unwrap();
    assert!(
        document
            .symbols
            .iter()
            .all(|symbol| symbol.span.source == app)
    );
    let answer = snapshot
        .document(library)
        .unwrap()
        .def_map
        .definitions()
        .find(|definition| definition.name == "answer")
        .unwrap();
    let call_start = text.rfind("answer()").unwrap();
    let (id, call) = document
        .typeck_results
        .resolved_call_containing(app, call_start)
        .unwrap();
    assert_eq!(call, &ResolvedCall::Definition(answer.id));
    assert_eq!(
        document.typeck_results.resolved_call(id),
        snapshot.analysis().typeck_results.resolved_call(id)
    );
    let field = document
        .symbols
        .iter()
        .find(|symbol| {
            symbol.kind == SymbolKind::Field && symbol.span.start == text.rfind("value").unwrap()
        })
        .unwrap();
    assert!(field.definition_id.is_some(), "{field:?}");
    assert_eq!(field.definition_id.unwrap().source, library);
    assert_eq!(field.inferred_type, Some(rils_frontend::Type::I32));
    let start = text.rfind("record.value").unwrap();
    let field_id = document.typeck_results.expression_ids_at(Span::in_source(
        app,
        start,
        start + "record.value".len(),
    ))[0];
    let binding = document.typeck_results.resolved_field(field_id).unwrap();
    let rils_frontend::semantic::RecordOwner::Source {
        ref name,
        declaration,
    } = binding.owner
    else {
        panic!("expected source record")
    };
    assert_eq!(name.as_ref(), "library::Record");
    assert_eq!(declaration.source, library);
    assert_eq!(binding.index, 0);
    assert_eq!(
        Some(binding),
        snapshot.analysis().typeck_results.resolved_field(field_id)
    );
    assert!(
        document
            .typeck_results
            .expression_ids_at(Span::in_source(library, 0, 1))
            .is_empty()
    );
}

#[test]
fn unchanged_field_expression_rebinds_after_a_dependency_layout_edit() {
    let mut session = CompilationSession::default();
    let project = session.register_project("field-edit");
    let reader = include_str!("fixtures/document_views/field_reader.rils");
    let app = module(&mut session, project, "reader", reader);
    let original = include_str!("fixtures/document_views/library.rils");
    let revised = original.replace("pub value: i32", "pub tag: u64, pub value: i32");
    let start = reader.find("record.value").unwrap();
    let span = Span::in_source(app, start, start + "record.value".len());
    for (library, expected) in [(original, 0), (revised.as_str(), 1)] {
        module(&mut session, project, "library", library);
        let snapshot = session
            .analyze_project_cached(project, &HostContract::new())
            .unwrap();
        assert!(
            snapshot.analysis().first_error().is_none(),
            "{:?}",
            snapshot.analysis().diagnostics
        );
        let types = &snapshot.document(app).unwrap().typeck_results;
        let id = types.expression_ids_at(span)[0];
        assert_eq!(types.resolved_field(id).unwrap().index, expected);
    }
}

#[test]
fn document_views_route_project_trait_errors_to_the_declaring_file() {
    let mut session = CompilationSession::default();
    let project = session.register_project("trait-views");
    let api = module(
        &mut session,
        project,
        "api",
        include_str!("fixtures/trait_identity/api.rils"),
    );
    let bridge = module(
        &mut session,
        project,
        "bridge",
        include_str!("fixtures/trait_identity/bridge.rils"),
    );
    let duplicate = module(
        &mut session,
        project,
        "duplicate",
        include_str!("fixtures/trait_identity/duplicate.rils"),
    );
    let snapshot = session
        .analyze_project_cached(project, &HostContract::new())
        .unwrap();
    assert!(snapshot.document(api).unwrap().diagnostics.is_empty());
    assert!(snapshot.document(bridge).unwrap().diagnostics.is_empty());
    let document = snapshot.document(duplicate).unwrap();
    assert!(!document.impl_coherence_diagnostics.is_empty());
    assert!(
        document
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.span.source == duplicate)
    );
    assert_eq!(
        document.impl_coherence_diagnostics,
        snapshot.analysis().impl_coherence_diagnostics
    );
    assert_eq!(
        document.verified_trait_impls,
        snapshot.analysis().verified_trait_impls
    );
}

#[test]
fn document_views_split_combined_roots_and_keep_an_empty_entry() {
    let mut session = CompilationSession::default();
    let project = session.register_project("roots");
    let mut sources = Vec::new();
    for (name, text) in [
        (
            "first",
            include_str!("fixtures/document_views/library.rils"),
        ),
        ("second", include_str!("fixtures/trait_identity/api.rils")),
        ("empty", ""),
    ] {
        let source = session.sources_mut().set_source(name, text);
        let program = session.sources().parse(source).unwrap();
        session
            .project_syntax_mut(project)
            .unwrap()
            .push_root(program);
        sources.push(source);
    }
    session
        .project_mut(project)
        .unwrap()
        .set_entry_source(sources[2]);
    let snapshot = session
        .analyze_project_cached(project, &HostContract::new())
        .unwrap();
    for &source in &sources {
        let document = snapshot.document(source).unwrap();
        assert!(
            document
                .symbols
                .iter()
                .all(|symbol| symbol.span.source == source)
        );
        assert!(
            document
                .def_map
                .definitions()
                .all(|definition| definition.span.source == source)
        );
        assert!(
            !document.visible_names(source, 0).is_empty(),
            "combined roots share a lexical namespace"
        );
    }
    assert!(snapshot.document(sources[2]).unwrap().symbols.is_empty());
}

#[test]
fn document_views_keep_final_callable_contracts_and_diagnostics() {
    let mut session = CompilationSession::default();
    let project = session.register_project("callbacks");
    let callback = module(
        &mut session,
        project,
        "callback",
        include_str!("fixtures/document_views/callback.rils"),
    );
    let user = module(
        &mut session,
        project,
        "user",
        include_str!("fixtures/document_views/callback_user.rils"),
    );
    let snapshot = session
        .analyze_project_cached(project, &HostContract::new())
        .unwrap();
    assert!(snapshot.document(callback).unwrap().diagnostics.is_empty());
    let document = snapshot.document(user).unwrap();
    assert!(
        !document.callable_diagnostics.is_empty(),
        "{:?}",
        document.diagnostics
    );
    assert_eq!(
        document.callable_diagnostics,
        snapshot.analysis().callable_diagnostics
    );
    assert!(
        document
            .callable_diagnostics
            .iter()
            .all(|diagnostic| diagnostic.span.source == user)
    );
    let program = session.sources().parse(callback).unwrap();
    let rils_frontend::ast::Stmt::Function { body, .. } = &program.statements[0] else {
        panic!("function fixture");
    };
    assert_eq!(
        snapshot
            .document(callback)
            .unwrap()
            .typeck_results
            .callable_capabilities
            .parameters(body.span),
        Some(&[Some(rils_frontend::semantic::CallableKind::Once)][..])
    );
}
