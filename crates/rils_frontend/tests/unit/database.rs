use super::*;

#[test]
fn project_cache_build_count_changes_only_when_inputs_change() {
    let mut session = CompilationSession::default();
    let project = session.register_project("api");
    let text = include_str!("../fixtures/project_cache/library.rils");
    let source = session.sources_mut().set_source("api.rils", text);
    let module = session
        .project_mut(project)
        .unwrap()
        .register("api", source);
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module, program);
    let host = rils_host::HostContract::new();
    let snapshot = session.analyze_project_cached(project, &host).unwrap();
    assert_eq!(session.next_analysis_generation, 1);
    for _ in 0..5 {
        assert!(std::sync::Arc::ptr_eq(
            &snapshot,
            &session.analyze_project_cached(project, &host).unwrap()
        ));
        assert!(session.project_analysis(project, &host).is_some());
    }
    assert_eq!(session.next_analysis_generation, 1);
    session.update_source(
        source,
        "api.rils",
        include_str!("../fixtures/project_cache/library_changed.rils"),
        ParseCapabilities::USER,
    );
    assert!(session.project_snapshot(project, &host).is_none());
    let program = session.sources().parse(source).unwrap();
    session
        .project_syntax_mut(project)
        .unwrap()
        .insert_module(module, program);
    session.analyze_project_cached(project, &host).unwrap();
    assert_eq!(session.next_analysis_generation, 2);
}

#[test]
fn project_rebuilds_preserve_ids_and_qualify_same_named_modules() {
    let mut session = CompilationSession::default();
    let first = session.register_project("one");
    let second = session.register_project("two");
    session.clear_projects();
    assert!(session.project_id("one").is_none());
    assert_eq!(session.register_project("two"), second);
    assert_eq!(session.register_project("one"), first);
    for (project, source) in [(first, SourceId::new(1)), (second, SourceId::new(2))] {
        session
            .project_mut(project)
            .unwrap()
            .register("api", source);
    }
    let one = session
        .resolve_module(first, SourceId::new(1), "crate::api")
        .unwrap();
    let two = session
        .resolve_module(second, SourceId::new(2), "crate::api")
        .unwrap();
    assert_eq!(one.module, two.module);
    assert_ne!(one, two);
    assert_eq!(session.module(one).unwrap().source, Some(SourceId::new(1)));
    assert_eq!(session.module(two).unwrap().source, Some(SourceId::new(2)));
}

#[test]
fn source_ids_survive_edits_and_parsing_is_revision_scoped() {
    let mut database = SourceDatabase::default();
    let id = database.set_source("src/main.rils", "let value = 1;");
    let first = database.parse(id).expect("initial source parses");

    assert_eq!(database.set_source("src/main.rils", "let value = 20;"), id);
    assert_eq!(database.revision(id), Some(1));
    let second = database.parse(id).expect("updated source parses");
    let crate::ast::Stmt::Let {
        span: first_span, ..
    } = &first.statements[0]
    else {
        panic!("expected first let statement");
    };
    let crate::ast::Stmt::Let {
        span: second_span, ..
    } = &second.statements[0]
    else {
        panic!("expected second let statement");
    };
    assert_ne!(*first_span, *second_span);

    database.set_source("src/main.rils", "let value = 20;");
    assert_eq!(database.revision(id), Some(1));
}

#[test]
fn invalid_edits_keep_a_tooling_snapshot_without_changing_strict_parse() {
    let mut database = SourceDatabase::default();
    let id = database.set_source("src/main.rils", "fn value() { 1 }");
    let previous = database.parse(id).expect("initial source parses");

    database.set_source("src/main.rils", "fn value() { 1 }\nlet broken = ;");

    assert!(database.parse(id).is_err());
    let snapshot = database
        .last_valid_parse(id)
        .expect("last valid syntax snapshot");
    assert_eq!(snapshot.statements.len(), previous.statements.len());
    assert!(matches!(
        &snapshot.statements[0],
        crate::ast::Stmt::Function { name, .. } if name == "value"
    ));

    database.set_source("src/main.rils", "fn fixed() { 2 }");
    assert!(database.last_valid_parse(id).is_none());
}

#[test]
fn reserved_source_starts_its_first_text_at_revision_zero() {
    let mut database = SourceDatabase::default();
    let id = database.reserve("src/lib.rils");

    database.set_source_with_id(id, "src/lib.rils", "fn value() { 1 }");

    assert_eq!(database.revision(id), Some(0));
    assert!(database.parse(id).is_ok());
}

#[test]
fn source_parsing_uses_explicit_capabilities() {
    let source = "fn identity(value: _) -> _ {}";
    let mut database = SourceDatabase::default();
    let user_id = database.set_source("src/main.rils", source);
    assert!(database.parse(user_id).is_err());
    assert_eq!(
        database.parse_capabilities(user_id),
        Some(crate::parser::ParseCapabilities::USER)
    );

    let stdlib_id = database.set_source_with_capabilities(
        "stdlib/core.rils",
        source,
        crate::parser::ParseCapabilities::STANDARD_LIBRARY,
    );
    assert!(database.parse(stdlib_id).is_ok());
    assert_eq!(
        database.parse_capabilities(stdlib_id),
        Some(crate::parser::ParseCapabilities::STANDARD_LIBRARY)
    );
}

#[test]
fn changing_capabilities_reparses_an_unchanged_source() {
    let source = "fn identity(value: _) -> _ {}";
    let mut database = SourceDatabase::default();
    let id = database.set_source("stdlib/core.rils", source);
    assert!(database.parse(id).is_err());
    assert_eq!(database.revision(id), Some(0));

    database.set_source_with_capabilities(
        "stdlib/core.rils",
        source,
        crate::parser::ParseCapabilities::STANDARD_LIBRARY,
    );
    assert!(database.parse(id).is_ok());
    assert_eq!(database.revision(id), Some(0));
    assert!(database.last_valid_parse(id).is_none());
}

#[test]
fn module_graph_creates_stable_parent_nodes() {
    let mut graph = ModuleGraph::default();
    let source = SourceId::new(7);
    let child = graph.register("foo::bar", source);
    let parent = graph.module_by_path("foo").expect("parent module");

    assert_eq!(graph.module(child).unwrap().parent, Some(parent.id));
    assert_eq!(graph.module(child).unwrap().source, Some(source));
    assert_eq!(graph.register("foo::bar", source), child);
}

#[test]
fn module_graph_resolves_sources_relative_paths_and_children() {
    let mut graph = ModuleGraph::default();
    let main = graph.register("main", SourceId::new(1));
    let foo = graph.register("foo", SourceId::new(2));
    let bar = graph.register("foo::bar", SourceId::new(3));

    assert_eq!(graph.module_for_source(SourceId::new(3)).unwrap().id, bar);
    assert_eq!(graph.resolve(main, "crate::foo::bar").unwrap().id, bar);
    assert_eq!(graph.resolve(bar, "self").unwrap().id, bar);
    assert_eq!(graph.resolve(bar, "super").unwrap().id, foo);
    assert_eq!(
        graph
            .children(foo)
            .map(|module| module.id)
            .collect::<Vec<_>>(),
        vec![bar]
    );
}

#[test]
fn project_semantic_index_exposes_one_shared_module_view() {
    let mut index = ProjectSemanticIndex::default();
    let main_source = SourceId::new(10);
    let child_source = SourceId::new(11);
    index.register("main", main_source);
    let child = index.register("feature::child", child_source);

    assert_eq!(index.module(child_source).unwrap().id, child);
    assert_eq!(
        index
            .resolve(main_source, "crate::feature::child")
            .unwrap()
            .id,
        child
    );
    assert!(index.modules().any(|module| module.id == child));
}

#[test]
fn project_semantic_index_collects_document_definitions() {
    let source = SourceId::new(20);
    let analysis =
        crate::analysis::analyze_with_source_id("fn value() { 1 }", source, &HashMap::new())
            .unwrap();
    let definition = analysis
        .def_map
        .definitions()
        .find(|definition| definition.name == "value")
        .unwrap()
        .clone();
    let mut index = ProjectSemanticIndex::default();

    index.index_def_map(&analysis.def_map);

    assert_eq!(index.definition(definition.id), Some(&definition));
}

#[test]
fn compilation_session_keeps_project_and_source_identities_together() {
    let mut session = CompilationSession::default();
    let first = session.register_project("workspace/first");
    let second = session.register_project("workspace/second");
    let first_source = session
        .sources_mut()
        .set_source("first/src/main.rils", "fn main() {}");
    let second_source = session
        .sources_mut()
        .set_source("second/src/main.rils", "fn main() {}");

    let first_module = session
        .project_mut(first)
        .unwrap()
        .register("main", first_source);
    let second_module = session
        .project_mut(second)
        .unwrap()
        .register("main", second_source);

    assert_ne!(first, second);
    assert_eq!(session.register_project("workspace/first"), first);
    assert_eq!(session.project_id("workspace/second"), Some(second));
    assert_eq!(
        session
            .project(first)
            .unwrap()
            .module(first_source)
            .unwrap()
            .id,
        first_module
    );
    assert_eq!(
        session
            .project(second)
            .unwrap()
            .module(second_source)
            .unwrap()
            .id,
        second_module
    );
    assert_ne!(first_source, second_source);
}

#[test]
fn compilation_session_keeps_module_programs_structured() {
    let mut session = CompilationSession::default();
    let project = session.register_project("workspace/app");
    let main_source = session
        .sources_mut()
        .set_source("app/src/main.rils", "pub fn main() {}");
    let util_source = session
        .sources_mut()
        .set_source("app/src/util.rils", "pub fn value() { 1 }");
    let main_module = session
        .project_mut(project)
        .unwrap()
        .register("main", main_source);
    let util_module = session
        .project_mut(project)
        .unwrap()
        .register("support::util", util_source);
    let main_program = session.sources().parse(main_source).unwrap();
    let util_program = session.sources().parse(util_source).unwrap();

    let syntax = session.project_syntax_mut(project).unwrap();
    syntax.insert_module(main_module, main_program);
    syntax.insert_module(util_module, util_program);

    let syntax = session.project_syntax(project).unwrap();
    assert_eq!(syntax.modules().len(), 2);
    assert!(syntax.module(main_module).is_some());
    assert!(syntax.module(util_module).is_some());

    assert_eq!(
        session
            .project(project)
            .unwrap()
            .module(main_source)
            .unwrap()
            .path,
        "main"
    );
    assert_eq!(
        session
            .project(project)
            .unwrap()
            .module(util_source)
            .unwrap()
            .path,
        "support::util"
    );
}

#[test]
fn compilation_session_invalidates_cached_analysis_on_input_or_host_changes() {
    let mut session = CompilationSession::default();
    let project = session.register_project("workspace/app");
    let host = rils_host::HostContract::new();
    session.set_project_analysis(project, &host, crate::analysis::DocumentAnalysis::default());
    assert!(session.project_analysis(project, &host).is_some());

    let mut changed_host = host.clone();
    changed_host
        .register_type(
            "game::Object",
            None::<&str>,
            rils_host::HostTypeTransport::HostHandle,
        )
        .unwrap();
    assert!(session.project_analysis(project, &changed_host).is_none());

    session
        .sources_mut()
        .set_source("app/main.rils", "fn main() {}");
    assert!(session.project_analysis(project, &host).is_none());
}

#[test]
fn live_updates_invalidate_source_owners_and_transitive_dependents_only() {
    use crate::parser::ParseCapabilities;
    let mut session = CompilationSession::default();
    let source = session
        .sources_mut()
        .set_source("library/prelude.rils", "fn before() {}");
    let library = session.register_project("library");
    let app = session.register_project("app");
    let consumer = session.register_project("consumer");
    let other = session.register_project("other");
    session
        .project_mut(library)
        .unwrap()
        .set_entry_source(source);
    session.project_mut(app).unwrap().add_dependency(library);
    session.project_mut(consumer).unwrap().add_dependency(app);
    let host = rils_host::HostContract::new();
    for project in [library, app, consumer, other] {
        session.set_project_analysis(project, &host, crate::analysis::DocumentAnalysis::default());
    }
    session.update_source(
        source,
        "library/prelude.rils",
        "fn before() {}",
        ParseCapabilities::USER,
    );
    assert!(session.project_analysis(library, &host).is_some());
    session.update_source(
        source,
        "library/prelude.rils",
        "fn after() {}",
        ParseCapabilities::USER,
    );
    for project in [library, app, consumer] {
        assert!(session.project_analysis(project, &host).is_none());
    }
    assert!(session.project_analysis(other, &host).is_some());
    let module = session.sources().source_id("library/prelude.rils").unwrap();
    session
        .project_mut(other)
        .unwrap()
        .register("module", module);
    session.set_project_analysis(other, &host, crate::analysis::DocumentAnalysis::default());
    session.update_source(
        source,
        "library/prelude.rils",
        "fn final_value() {}",
        ParseCapabilities::USER,
    );
    assert!(session.project_analysis(other, &host).is_none());
    session.set_project_analysis(other, &host, crate::analysis::DocumentAnalysis::default());
    session.update_source(
        source,
        "library/prelude.rils",
        "fn final_value() {}",
        ParseCapabilities::STANDARD_LIBRARY,
    );
    assert!(session.project_analysis(other, &host).is_none());
}
