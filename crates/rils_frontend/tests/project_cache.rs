use rils_frontend::{
    CompilationSession, ParseCapabilities, ProjectCacheError, ProjectId, SourceId,
};
use rils_host::HostContract;
use std::sync::Arc;

const BEFORE: &str = include_str!("fixtures/stable_identities/before.rils");
const AFTER: &str = include_str!("fixtures/stable_identities/reordered.rils");

fn install(session: &mut CompilationSession, project: ProjectId, source: SourceId) {
    let module = session.project(project).unwrap().module(source).unwrap().id;
    let program = session
        .sources()
        .parse(source)
        .unwrap_or_else(|_| session.sources().last_valid_parse(source).unwrap());
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module, program);
}

fn project(session: &mut CompilationSession, name: &str, text: &str) -> (ProjectId, SourceId) {
    let id = session.register_project(name);
    let source = session
        .sources_mut()
        .set_source(format!("{name}.rils"), text);
    session.project_mut(id).unwrap().register(name, source);
    install(session, id, source);
    (id, source)
}

#[test]
fn project_cache_reuses_snapshots_but_refreshes_exports_and_signatures() {
    let mut session = CompilationSession::default();
    let (id, source) = project(&mut session, "api", BEFORE);
    let host = HostContract::new();
    let before = session.analyze_project_cached(id, &host).unwrap();
    assert!(before.analysis().first_error().is_none());
    assert!(Arc::ptr_eq(
        &before,
        &session.analyze_project_cached(id, &host).unwrap()
    ));
    session.update_source(source, "api.rils", BEFORE, ParseCapabilities::USER);
    assert!(Arc::ptr_eq(
        &before,
        session.project_snapshot(id, &host).unwrap()
    ));
    session.update_source(source, "api.rils", AFTER, ParseCapabilities::USER);
    assert!(session.project_snapshot(id, &host).is_none());
    install(&mut session, id, source);
    let after = session.analyze_project_cached(id, &host).unwrap();
    let export = |snapshot: &rils_frontend::ProjectSemanticSnapshot| {
        snapshot.exports()["api"]
            .iter()
            .find(|item| item.name == "exposed")
            .unwrap()
            .definition_id
    };
    assert_ne!(export(&before), export(&after));
    assert!(!Arc::ptr_eq(&before, &after));
    session.update_source(
        source,
        "api.rils",
        include_str!("fixtures/stable_identities/signature.rils"),
        ParseCapabilities::USER,
    );
    install(&mut session, id, source);
    let changed = session.analyze_project_cached(id, &host).unwrap();
    assert!(
        !changed.exports()["api"]
            .iter()
            .any(|item| item.name == "exposed")
    );
    assert!(
        changed.exports()["api"]
            .iter()
            .find(|item| item.name == "compute")
            .unwrap()
            .detail
            .as_ref()
            .unwrap()
            .contains("string")
    );
}

#[test]
fn project_cache_tracks_empty_inputs_initialization_and_parser_capabilities() {
    let mut session = CompilationSession::default();
    let host = HostContract::new();
    let id = session.register_project("api");
    let source = session.sources_mut().reserve("api.rils");
    session.project_mut(id).unwrap().register("api", source);
    install(&mut session, id, source);
    let empty = session.analyze_project_cached(id, &host).unwrap();
    session.update_source(source, "api.rils", BEFORE, ParseCapabilities::USER);
    assert_eq!(session.sources().revision(source), Some(0));
    assert!(session.project_snapshot(id, &host).is_none());
    install(&mut session, id, source);
    let filled = session.analyze_project_cached(id, &host).unwrap();
    assert!(!Arc::ptr_eq(&empty, &filled));
    session.update_source(
        source,
        "api.rils",
        BEFORE,
        ParseCapabilities::STANDARD_LIBRARY,
    );
    assert_eq!(session.sources().revision(source), Some(0));
    assert!(session.project_snapshot(id, &host).is_none());
    install(&mut session, id, source);
    let trusted = session.analyze_project_cached(id, &host).unwrap();
    assert!(!Arc::ptr_eq(&filled, &trusted));
    session.update_source(source, "api.rils", "", ParseCapabilities::USER);
    install(&mut session, id, source);
    let deleted = session.analyze_project_cached(id, &host).unwrap();
    assert!(
        !deleted
            .exports()
            .values()
            .flatten()
            .any(|item| item.name == "compute")
    );
    assert!(Arc::ptr_eq(
        &deleted,
        &session.analyze_project_cached(id, &host).unwrap()
    ));
}

#[test]
fn unfinished_editor_text_reuses_installed_syntax_and_dependents_until_the_next_valid_edit() {
    let mut session = CompilationSession::default();
    let host = HostContract::new();
    let (library, source) = project(&mut session, "library", BEFORE);
    let (app, _) = project(&mut session, "app", "fn main() {}");
    session.project_mut(app).unwrap().add_dependency(library);
    let exports = session.analyze_project_cached(library, &host).unwrap();
    let consumer = session.analyze_project_cached(app, &host).unwrap();
    for invalid in ["fn unfinished(", "fn unfinished(x:"] {
        assert!(
            session
                .update_editor_source(
                    source,
                    "library.rils".into(),
                    invalid.into(),
                    ParseCapabilities::USER
                )
                .is_some()
        );
        assert!(session.sources().parse_result(source).unwrap().is_err());
        assert!(Arc::ptr_eq(
            &exports,
            session.project_snapshot(library, &host).unwrap()
        ));
        assert!(Arc::ptr_eq(
            &consumer,
            session.project_snapshot(app, &host).unwrap()
        ));
    }
    assert!(
        session
            .update_editor_source(
                source,
                "library.rils".into(),
                AFTER.into(),
                ParseCapabilities::USER
            )
            .is_none()
    );
    assert!(session.project_snapshot(library, &host).is_none());
    assert!(session.project_snapshot(app, &host).is_none());
    // Another invalid edit in the same batch cannot resurrect the older snapshot.
    assert!(
        session
            .update_editor_source(
                source,
                "library.rils".into(),
                "fn (".into(),
                ParseCapabilities::USER
            )
            .is_some()
    );
    assert!(session.project_snapshot(library, &host).is_none());
    assert!(
        session
            .update_editor_source(
                source,
                "library.rils".into(),
                "fn (".into(),
                ParseCapabilities::STANDARD_LIBRARY
            )
            .is_none()
    );
    assert!(session.sources().last_valid_parse(source).is_none());
}

#[test]
fn project_cache_separates_invalid_input_from_retained_declaration_revisions() {
    let mut session = CompilationSession::default();
    let (id, source) = project(&mut session, "api", BEFORE);
    let host = HostContract::new();
    let before = session.analyze_project_cached(id, &host).unwrap();
    session.update_source(
        source,
        "api.rils",
        include_str!("fixtures/stable_identities/invalid.rils"),
        ParseCapabilities::USER,
    );
    install(&mut session, id, source);
    let invalid = session.analyze_project_cached(id, &host).unwrap();
    assert!(session.sources().parse(source).is_err());
    assert_eq!(invalid.analysis().source_revisions[&source], 0);
    assert_eq!(session.sources().revision(source), Some(1));
    assert!(!Arc::ptr_eq(&before, &invalid));
    assert!(Arc::ptr_eq(
        &invalid,
        &session.analyze_project_cached(id, &host).unwrap()
    ));
}

#[test]
fn project_cache_invalidates_transitive_consumers_for_source_topology_and_host_changes() {
    let mut session = CompilationSession::default();
    let (library, source) = project(
        &mut session,
        "library",
        include_str!("fixtures/project_cache/library.rils"),
    );
    let (app, _) = project(
        &mut session,
        "app",
        include_str!("fixtures/project_cache/app.rils"),
    );
    let (consumer, _) = project(
        &mut session,
        "consumer",
        include_str!("fixtures/project_cache/consumer.rils"),
    );
    let (other, _) = project(&mut session, "other", BEFORE);
    session.project_mut(app).unwrap().add_dependency(library);
    session.project_mut(consumer).unwrap().add_dependency(app);
    let host = HostContract::new();
    assert_eq!(
        session.analyze_project_cached(app, &host).unwrap_err(),
        ProjectCacheError::UnavailableDependency(library)
    );
    for id in [library, app, consumer, other] {
        let snapshot = session.analyze_project_cached(id, &host).unwrap();
        assert!(
            snapshot.analysis().first_error().is_none(),
            "{id:?}: {:?}",
            snapshot.analysis().diagnostics
        );
    }
    let unrelated = session.project_snapshot(other, &host).unwrap().clone();
    session.update_source(
        source,
        "library.rils",
        include_str!("fixtures/project_cache/library_changed.rils"),
        ParseCapabilities::USER,
    );
    for id in [library, app, consumer] {
        assert!(session.project_snapshot(id, &host).is_none());
    }
    assert!(Arc::ptr_eq(
        &unrelated,
        session.project_snapshot(other, &host).unwrap()
    ));
    install(&mut session, library, source);
    for id in [library, app, consumer] {
        session.analyze_project_cached(id, &host).unwrap();
    }
    let mut changed_host = host.clone();
    changed_host
        .register_function(
            19,
            "host::answer",
            rils_frontend::FunctionSignature::fixed(vec![], rils_frontend::Type::I32),
            "test",
        )
        .unwrap();
    assert!(session.project_snapshot(library, &changed_host).is_none());
    session
        .analyze_project_cached(library, &changed_host)
        .unwrap();
    for id in [app, consumer] {
        assert!(session.project_snapshot(id, &host).is_none());
    }
    for id in [app, consumer] {
        session.analyze_project_cached(id, &host).unwrap();
    }
    session.replace_project(library, Default::default());
    for id in [library, app, consumer] {
        assert!(session.project_snapshot(id, &host).is_none());
    }
    assert!(Arc::ptr_eq(
        &unrelated,
        session.project_snapshot(other, &host).unwrap()
    ));
}

#[test]
fn project_cache_tracks_root_syntax_sources_without_a_module_registration() {
    let mut session = CompilationSession::default();
    let library = session.register_project("library");
    let source = session.sources_mut().set_source(
        "root.rils",
        include_str!("fixtures/project_cache/library.rils"),
    );
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(library)
        .unwrap()
        .push_root(program);
    let (consumer, _) = project(
        &mut session,
        "consumer",
        include_str!("fixtures/project_cache/library.rils"),
    );
    session
        .project_mut(consumer)
        .unwrap()
        .add_dependency(library);
    let host = HostContract::new();
    for id in [library, consumer] {
        session.analyze_project_cached(id, &host).unwrap();
    }
    session.update_source(
        source,
        "root.rils",
        include_str!("fixtures/project_cache/library_changed.rils"),
        ParseCapabilities::USER,
    );
    for id in [library, consumer] {
        assert!(session.project_snapshot(id, &host).is_none());
    }
}

#[test]
fn root_crate_edits_keep_external_dependency_valid_and_support_raw_document_views() {
    let mut session = CompilationSession::default();
    let app = session.register_project("app");
    let dep_source = session
        .sources_mut()
        .set_source("dep/lib.rils", "pub fn answer() -> i32 { 42 }");
    let main_source = session
        .sources_mut()
        .set_source("src/main.rils", "fn main() -> i32 { dep::answer() }");
    let dep_mod = {
        let project = session.project_mut(app).unwrap();
        let id = project.register("dep", dep_source);
        project.register_dependency_source(dep_source, "dep");
        id
    };
    let main_mod = session.project_mut(app).unwrap().register("", main_source);
    let dep_program = session.sources().parse(dep_source).unwrap();
    let main_program = session.sources().parse(main_source).unwrap();
    {
        let syntax = session.project_syntax_mut(app).unwrap();
        syntax.insert_module(dep_mod, dep_program.clone());
        syntax.insert_module(main_mod, main_program);
    }

    let host = HostContract::new();
    let first = session.analyze_project_cached(app, &host).unwrap();
    assert!(first.analysis().diagnostics.is_empty());
    assert!(first.document_raw(dep_source).is_some());
    assert!(first.document(main_source).is_some());

    // Add a new function at root `""` (`main.rils`) — must reanalyze root without erroring
    // or breaking the external dependency package `dep`.
    session.update_source(
        main_source,
        "src/main.rils",
        "fn helper(x: i32) -> i32 { x + 1 }\nfn main() -> i32 { helper(dep::answer()) }",
        ParseCapabilities::USER,
    );
    let updated_main = session.sources().parse(main_source).unwrap();
    {
        let syntax = session.project_syntax_mut(app).unwrap();
        syntax.insert_module(dep_mod, dep_program);
        syntax.insert_module(main_mod, updated_main);
    }
    let second = session.analyze_project_cached(app, &host).unwrap();
    assert!(second.analysis().diagnostics.is_empty());
    assert!(
        second
            .document_raw(dep_source)
            .unwrap()
            .diagnostics
            .is_empty()
    );
    assert!(second.document(main_source).unwrap().diagnostics.is_empty());
}
