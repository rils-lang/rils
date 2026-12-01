use rils_frontend::{
    CompilationSession, DefId, ModuleId, ProjectId, ProjectSemanticIndex, SourceId, SymbolKind,
    analysis::DocumentAnalysis, analyze_project_with_host, parser::ParseCapabilities,
};

const BEFORE: &str = include_str!("fixtures/stable_identities/before.rils");
const REORDERED: &str = include_str!("fixtures/stable_identities/reordered.rils");
const DELETED: &str = include_str!("fixtures/stable_identities/deleted.rils");
const INVALID: &str = include_str!("fixtures/stable_identities/invalid.rils");

#[test]
fn stable_identities_never_guess_between_duplicate_declarations() {
    let mut sources = rils_frontend::SourceDatabase::default();
    let mut previous = std::collections::HashSet::new();
    for text in [
        include_str!("fixtures/stable_identities/ambiguous.rils"),
        include_str!("fixtures/stable_identities/ambiguous_reordered.rils"),
    ] {
        let source = sources.set_source("ambiguous.rils", text);
        let program = sources.parse(source).unwrap();
        let mut resolver = rils_frontend::semantic::DeclarationTypeResolver::from_programs([(
            &[] as &[String],
            &program,
        )]);
        resolver.retain_source_identities(&sources, &program);
        let analysis = rils_frontend::analyze_module_with_host_and_declarations(
            &program,
            source,
            &[],
            &rils_host::HostContract::new(),
            &Default::default(),
            &resolver,
        );
        assert!(analysis.first_error().is_some());
        let ids = analysis
            .def_map
            .definitions()
            .filter(|definition| definition.name == "repeated")
            .map(|definition| definition.id)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(ids.len(), 2);
        assert!(previous.is_disjoint(&ids));
        previous = ids;
    }
}

fn analyze(
    session: &mut CompilationSession,
    project: ProjectId,
    source: SourceId,
) -> DocumentAnalysis {
    let mut index = ProjectSemanticIndex::default();
    let old = index.register("api", source);
    let mapping = session.replace_project(project, index);
    let program = session
        .sources()
        .parse(source)
        .unwrap_or_else(|_| session.sources().last_valid_parse(source).unwrap());
    let syntax = session.project_syntax_mut(project).unwrap();
    *syntax = Default::default();
    syntax.insert_module(mapping[&old], program);
    session.prepare_project(project);
    let host = rils_host::HostContract::new();
    let result = analyze_project_with_host(
        session.project_syntax(project).unwrap(),
        session.project(project).unwrap().module_graph(),
        &host,
    );
    assert!(result.first_error().is_none(), "{:?}", result.diagnostics);
    session.set_project_analysis(project, &host, result.clone());
    result
}

fn definition(analysis: &DocumentAnalysis, name: &str) -> DefId {
    analysis
        .def_map
        .definitions()
        .find(|d| {
            d.name == name
                && matches!(
                    &d.container,
                    Some(rils_frontend::SymbolContainer::Module(module)) if module == "api"
                )
        })
        .unwrap()
        .id
}

#[test]
fn stable_identities_preserve_declarations_and_bodies_but_refresh_revision() {
    let mut session = CompilationSession::default();
    let project = session.register_project("one");
    let source = session.sources_mut().set_source("api.rils", BEFORE);
    let before = analyze(&mut session, project, source);
    let compute = definition(&before, "compute");
    let previous_impls = before.def_map.impls().map(|(_, id)| id).collect::<Vec<_>>();
    session.update_source(source, "api.rils", REORDERED, ParseCapabilities::USER);
    assert!(
        session
            .project_analysis(project, &rils_host::HostContract::new())
            .is_none()
    );
    let after = analyze(&mut session, project, source);
    for old in before
        .def_map
        .definitions()
        .filter(|d| d.kind != SymbolKind::Parameter && d.name != "exposed")
    {
        let current = after
            .def_map
            .definition(old.id)
            .unwrap_or_else(|| panic!("lost {old:?}"));
        assert_eq!((&current.name, current.kind), (&old.name, old.kind));
    }
    assert_eq!(compute, definition(&after, "compute"));
    assert_eq!(before.def_map.body(compute), after.def_map.body(compute));
    assert_eq!(
        previous_impls,
        after.def_map.impls().map(|(_, id)| id).collect::<Vec<_>>()
    );
    assert_eq!(before.source_revisions[&source], 0);
    assert_eq!(after.source_revisions[&source], 1);
    let alias = after
        .symbols
        .iter()
        .find(|symbol| symbol.is_definition && symbol.name == "exposed")
        .unwrap();
    assert_eq!(alias.definition_id, Some(definition(&after, "replacement")));
    assert_ne!(
        before.def_map.definition(compute).unwrap().span,
        after.def_map.definition(compute).unwrap().span
    );
}

#[test]
fn stable_identities_keep_invalid_snapshots_separate_and_retire_deleted_declarations() {
    let mut session = CompilationSession::default();
    let project = session.register_project("one");
    let source = session.sources_mut().set_source("api.rils", BEFORE);
    let first = analyze(&mut session, project, source);
    let compute = definition(&first, "compute");
    session.update_source(source, "api.rils", INVALID, ParseCapabilities::USER);
    assert!(session.sources().parse(source).is_err());
    let fallback = analyze(&mut session, project, source);
    assert_eq!(compute, definition(&fallback, "compute"));
    assert_eq!(fallback.source_revisions[&source], 0);
    assert_eq!(session.sources().revision(source), Some(1));
    session.update_source(source, "api.rils", REORDERED, ParseCapabilities::USER);
    assert_eq!(
        compute,
        definition(&analyze(&mut session, project, source), "compute")
    );
    session.update_source(source, "api.rils", DELETED, ParseCapabilities::USER);
    assert!(
        analyze(&mut session, project, source)
            .def_map
            .definition(compute)
            .is_none()
    );
    session.update_source(source, "api.rils", BEFORE, ParseCapabilities::USER);
    let restored = analyze(&mut session, project, source);
    let restored_id = definition(&restored, "compute");
    assert_ne!(compute, restored_id);
    session.update_source(
        source,
        "api.rils",
        include_str!("fixtures/stable_identities/signature.rils"),
        ParseCapabilities::USER,
    );
    let changed = analyze(&mut session, project, source);
    assert_eq!(restored_id, definition(&changed, "compute"));
    assert_ne!(
        restored
            .def_map
            .definition(restored_id)
            .unwrap()
            .inferred_type,
        changed
            .def_map
            .definition(restored_id)
            .unwrap()
            .inferred_type
    );
    assert!(changed.def_map.definition(compute).is_none());
}

fn modules(
    session: &mut CompilationSession,
    project: ProjectId,
    paths: &[(&str, SourceId)],
) -> Vec<ModuleId> {
    let mut index = ProjectSemanticIndex::default();
    let old = paths
        .iter()
        .map(|(path, source)| index.register(path, *source))
        .collect::<Vec<_>>();
    let mapping = session.replace_project(project, index);
    old.iter().map(|id| mapping[id]).collect()
}

#[test]
fn stable_identities_preserve_modules_across_discovery_order_and_retire_removed_paths() {
    let mut session = CompilationSession::default();
    let project = session.register_project("one");
    let a = session.sources_mut().reserve("a.rils");
    let b = session.sources_mut().reserve("b.rils");
    let added = session.sources_mut().reserve("added.rils");
    let old = modules(&mut session, project, &[("a", a), ("b", b)]);
    session.clear_projects();
    assert_eq!(session.register_project("one"), project);
    let reordered = modules(
        &mut session,
        project,
        &[("added", added), ("b", b), ("a", a)],
    );
    assert_eq!(old, [reordered[2], reordered[1]]);
    modules(&mut session, project, &[("b", b)]);
    assert!(
        session
            .project(project)
            .unwrap()
            .module_graph()
            .module(old[0])
            .is_none()
    );
    let recreated = modules(&mut session, project, &[("a", a), ("b", b)]);
    assert_ne!(old[0], recreated[0]);
    assert_eq!(old[1], recreated[1]);
    let other = session.register_project("two");
    modules(&mut session, other, &[("a", a)]);
    assert_ne!(
        session.resolve_module(project, a, "self"),
        session.resolve_module(other, a, "self")
    );
}

#[test]
fn stable_identities_reconcile_initial_registration_and_interrupted_rebuilds() {
    let mut session = CompilationSession::default();
    let project = session.register_project("one");
    let a = session.sources_mut().reserve("a.rils");
    let b = session.sources_mut().reserve("b.rils");
    let initial = session.project_mut(project).unwrap().register("a", a);
    let replaced = modules(&mut session, project, &[("b", b), ("a", a)]);
    assert_eq!(initial, replaced[1]);
    assert_ne!(initial, replaced[0]);

    // Loading can be interrupted after project registration, before discovery.
    for _ in 0..2 {
        session.clear_projects();
        assert_eq!(session.register_project("one"), project);
    }
    assert_eq!(
        modules(&mut session, project, &[("a", a), ("b", b)]),
        [replaced[1], replaced[0]]
    );
    // A successfully discovered empty topology really does retire its IDs.
    modules(&mut session, project, &[]);
    session.clear_projects();
    session.register_project("one");
    let recreated = modules(&mut session, project, &[("a", a)]);
    assert!(!replaced.contains(&recreated[0]));
}
