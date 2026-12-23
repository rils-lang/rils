use super::*;

fn workspace() -> (Server, Connection, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reexports");
    let (connection, client) = Connection::memory();
    // Keep the receiving endpoint alive while update_document publishes.
    let server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: ["one", "two"]
            .into_iter()
            .map(|name| Project::from_file(root.join(name).join("rils.toml")).unwrap())
            .collect(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    (server, client, root)
}

fn at(server: &Server, uri: &str, needle: &str) -> Value {
    let text = &server.documents[uri].text;
    let offset = text
        .find(needle)
        .or_else(|| text.find(&needle.replace('\n', "\r\n")))
        .unwrap();
    let [line, character] = position(text, offset);
    json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
}

fn declared_id(server: &Server, uri: &str, name: &str) -> rils_frontend::DefId {
    server.documents[uri]
        .analysis
        .as_ref()
        .unwrap()
        .def_map
        .definitions()
        .find(|definition| definition.name == name && definition.kind == SymbolKind::Function)
        .unwrap()
        .id
}

#[test]
fn edit_batch_publishes_each_affected_document_once_using_the_last_successful_parse() {
    let (mut server, client, root) = workspace();
    server.load_workspace().unwrap();
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let other = server
        .project_snapshot(&server.projects[1])
        .unwrap()
        .clone();
    let mut edits = PendingEdits::default();
    for (version, text) in [
        (
            2,
            include_str!("../fixtures/reexports/origin_reordered.rils"),
        ),
        (3, include_str!("../fixtures/reexports/invalid_edit.rils")),
    ] {
        edits
            .change(
                &mut server,
                &json!({"textDocument":{"uri":origin,"version":version},
            "contentChanges":[{"text":text}]}),
            )
            .unwrap();
    }
    assert!(client.receiver.is_empty());
    edits.flush(&mut server).unwrap();
    let mut published = HashSet::new();
    for message in client.receiver.try_iter() {
        let Message::Notification(notification) = message else {
            panic!("{message:?}")
        };
        assert_eq!(notification.method, "textDocument/publishDiagnostics");
        let uri = notification.params["uri"].as_str().unwrap().to_owned();
        if uri == origin {
            assert_eq!(notification.params["version"], 3);
            assert!(
                !notification.params["diagnostics"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(published.insert(uri));
    }
    assert!(published.contains(&origin) && published.contains(&main));
    assert_eq!(published.len(), server.projects[0].source_files().len());
    assert!(Arc::ptr_eq(
        &other,
        server.project_snapshot(&server.projects[1]).unwrap()
    ));
    let source = server.documents[&origin].source_id;
    let valid = server
        .compilation
        .sources()
        .last_valid_parse(source)
        .unwrap();
    let symbol = server
        .project_snapshot(&server.projects[0])
        .unwrap()
        .analysis()
        .def_map
        .definitions()
        .find(|symbol| symbol.name == "inserted" && symbol.span.source == source)
        .unwrap();
    assert_eq!(
        symbol.span,
        valid
            .statements
            .iter()
            .find_map(|statement| declaration_name_span(statement, "inserted"))
            .unwrap()
    );
}

#[test]
fn documents_reuse_final_project_results_without_extra_analysis() {
    use crate::document_analysis::DOCUMENT_ANALYSES;
    DOCUMENT_ANALYSES.set(0);
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    assert_eq!(
        DOCUMENT_ANALYSES.get(),
        0,
        "loading must use project results"
    );
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let source = server.documents[&origin].source_id;
    let unchanged = server.documents[&main].analysis.as_ref().unwrap().clone();
    for project in &server.projects {
        let snapshot = server.project_snapshot(project).unwrap();
        for document in server.documents.values().filter(|document| {
            server
                .project_for_source(document.source_id)
                .unwrap()
                .root()
                == project.root()
        }) {
            assert!(Arc::ptr_eq(
                snapshot.document(document.source_id).unwrap(),
                document.analysis.as_ref().unwrap()
            ));
        }
    }
    server
        .update_document(
            origin.clone(),
            include_str!("../fixtures/reexports/origin_reordered.rils").into(),
        )
        .unwrap();
    assert_eq!(
        DOCUMENT_ANALYSES.get(),
        0,
        "edits must not analyze before or after the project pass"
    );
    assert!(!Arc::ptr_eq(
        &unchanged,
        server.documents[&main].analysis.as_ref().unwrap()
    ));
    let snapshot = server
        .project_snapshot(&server.projects[0])
        .unwrap()
        .clone();
    let document = snapshot.document(source).unwrap();
    server
        .analyze_document_text(
            source,
            include_str!("../fixtures/reexports/origin_reordered.rils"),
            snapshot.visible_exports(),
        )
        .unwrap();
    assert_eq!(
        DOCUMENT_ANALYSES.get(),
        1,
        "only the temporary recovery overlay is analyzed independently"
    );
    assert!(Arc::ptr_eq(
        document,
        server.documents[&origin].analysis.as_ref().unwrap()
    ));
    server
        .update_document(
            origin.clone(),
            include_str!("../fixtures/reexports/invalid_edit.rils").into(),
        )
        .unwrap();
    assert!(
        server.documents[&origin].analysis.is_err(),
        "last-valid syntax cannot replace current parse errors"
    );
    assert_eq!(DOCUMENT_ANALYSES.get(), 1);
    assert!(
        server
            .project_snapshot(&server.projects[0])
            .unwrap()
            .document(source)
            .is_some(),
        "project exports still use retained declarations"
    );
    server
        .update_document(
            origin.clone(),
            include_str!("../fixtures/reexports/origin_reordered.rils").into(),
        )
        .unwrap();
    assert!(server.documents[&origin].analysis.is_ok());
    assert_eq!(DOCUMENT_ANALYSES.get(), 1);
}

#[test]
fn project_cache_is_shared_by_queries_and_isolated_from_recovery_and_other_projects() {
    use std::sync::Arc;
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    let before = server
        .project_snapshot(&server.projects[0])
        .unwrap()
        .clone();
    let other = server
        .project_snapshot(&server.projects[1])
        .unwrap()
        .clone();
    for _ in 0..3 {
        let items = server
            .completion(&at(&server, &main, "calculate, Data"))
            .unwrap();
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["filterText"] == "calculate")
        );
        assert!(Arc::ptr_eq(
            &before,
            server.project_snapshot(&server.projects[0]).unwrap()
        ));
        assert!(Arc::ptr_eq(
            before.visible_exports(),
            &server.external_exports_for_source(server.documents[&main].source_id)
        ));
    }
    // Recovery is an overlay; it cannot populate or mutate the shared snapshot.
    let source = server.documents[&origin].source_id;
    server
        .analyze_document_text(
            source,
            include_str!("../fixtures/reexports/origin_reordered.rils"),
            before.visible_exports(),
        )
        .unwrap();
    assert!(Arc::ptr_eq(
        &before,
        server.project_snapshot(&server.projects[0]).unwrap()
    ));
    server
        .update_document(
            origin,
            include_str!("../fixtures/reexports/origin_reordered.rils").into(),
        )
        .unwrap();
    assert!(!Arc::ptr_eq(
        &before,
        server.project_snapshot(&server.projects[0]).unwrap()
    ));
    assert!(Arc::ptr_eq(
        &other,
        server.project_snapshot(&server.projects[1]).unwrap()
    ));
}

#[test]
fn stable_identities_follow_live_edits_retargeting_and_deletion_across_projects() {
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    let other = path_to_file_uri(&root.join("two/src/origin.rils"));
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let api = path_to_file_uri(&root.join("one/src/api.rils"));
    let compute = declared_id(&server, &origin, "compute");
    let other_compute = declared_id(&server, &other, "compute");
    assert_ne!(compute, other_compute);
    let project = &server.projects[0];
    let project_id = server
        .compilation
        .project_id(&project_session_name(project))
        .unwrap();
    let source = server.documents[&origin].source_id;
    let module = server
        .compilation
        .resolve_module(project_id, source, "self")
        .unwrap();
    let original = server.documents[&origin].text.clone();
    let revisions = [
        include_str!("../fixtures/reexports/origin_reordered.rils"),
        include_str!("../fixtures/reexports/invalid_edit.rils"),
        include_str!("../fixtures/reexports/origin_reordered.rils"),
    ];
    for (version, text) in revisions.into_iter().enumerate() {
        server.handle_notification(Notification::new("textDocument/didChange".into(), json!({
            "textDocument":{"uri":origin,"version":version+1},"contentChanges":[{"text":text}]
        }))).unwrap();
        assert_eq!(
            server
                .compilation
                .resolve_module(project_id, source, "self"),
            Some(module)
        );
        assert_eq!(
            server.project_definition_by_id(compute).unwrap().name,
            "compute"
        );
        assert_eq!(declared_id(&server, &other, "compute"), other_compute);
        if version == 1 {
            assert!(server.documents[&origin].analysis.is_err());
        } else {
            assert_eq!(declared_id(&server, &origin, "compute"), compute);
            let location = server
                .definition(&at(&server, &main, "calculate(41)"), true)
                .unwrap();
            assert_eq!(location["uri"], origin);
            assert_eq!(location["range"]["start"]["line"], 4);
        }
    }
    server.reanalyze_documents();
    assert_eq!(declared_id(&server, &origin, "compute"), compute);
    assert_eq!(
        server
            .compilation
            .resolve_module(project_id, source, "self"),
        Some(module)
    );
    server
        .update_document(
            api,
            include_str!("../fixtures/reexports/retarget.rils").into(),
        )
        .unwrap();
    let replacement = declared_id(&server, &origin, "replacement");
    let caller = server.documents[&main].analysis.as_ref().unwrap();
    assert!(caller.symbols.iter().any(|symbol| !symbol.is_definition
        && symbol.name == "calculate"
        && symbol.definition_id == Some(replacement)));
    server
        .update_document(
            origin.clone(),
            include_str!("../fixtures/reexports/origin_deleted.rils").into(),
        )
        .unwrap();
    assert!(server.project_definition_by_id(compute).is_none());
    server.update_document(origin.clone(), original).unwrap();
    assert_ne!(declared_id(&server, &origin, "compute"), compute);
    assert!(server.project_definition_by_id(compute).is_none());
}

#[test]
fn constant_pattern_alias_navigates_to_its_source_and_tracks_edits() {
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let original = server.documents[&origin].text.clone();
    let with_flag = |value| format!("{original}\npub const ENABLED: bool = {value};\n");
    server
        .update_document(origin.clone(), with_flag(true))
        .unwrap();
    server
        .update_document(
            main.clone(),
            include_str!("../fixtures/reexports/constant_pattern.rils").into(),
        )
        .unwrap();
    let diagnostics = &server.documents[&main]
        .analysis
        .as_ref()
        .unwrap()
        .diagnostics;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let definition = server
        .definition(&at(&server, &main, "On =>"), true)
        .unwrap();
    assert_eq!(definition["uri"], origin);
    assert_eq!(
        definition["range"]["start"],
        at(&server, &origin, "ENABLED:")["position"]
    );
    server
        .update_document(origin.clone(), with_flag(false))
        .unwrap();
    let diagnostics = &server.documents[&main]
        .analysis
        .as_ref()
        .unwrap()
        .diagnostics;
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("missing true")),
        "{diagnostics:?}"
    );
    server
        .update_document(origin, format!("{original}\npub const ENABLED: u8 = 1;\n"))
        .unwrap();
    let document = &server.documents[&main];
    let error = document
        .analysis
        .as_ref()
        .unwrap()
        .pattern_diagnostics
        .first()
        .unwrap();
    assert_eq!(error.span.source, document.source_id);
    assert_eq!(&document.text[error.span.start..error.span.end], "On");
    assert!(error.message.contains("expected `bool`"), "{error:?}");
}

#[test]
fn reexports_share_navigation_hover_completion_and_reference_identity() {
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    for document in server.documents.values() {
        assert!(
            document.analysis.as_ref().unwrap().diagnostics.is_empty(),
            "{:?}",
            document.analysis
        );
    }
    let call = at(&server, &main, "calculate(41)");
    let definition = server.definition(&call, true).unwrap();
    assert_eq!(definition["uri"], origin);
    assert_eq!(
        definition["range"]["start"],
        at(&server, &origin, "compute")["position"]
    );
    let hover = server.hover(&call).unwrap();
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("value: i32"),
        "{hover}"
    );
    let field = server
        .definition(&at(&server, &main, "value\n"), true)
        .unwrap();
    assert_eq!(field["uri"], origin);
    let completion = server
        .completion(&at(&server, &main, "calculate, Data"))
        .unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "calculate"),
        "{completion}"
    );
    assert!(
        !completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "hidden")
    );
    let references = server.references(&at(&server, &origin, "compute")).unwrap();
    let locations = references.as_array().unwrap();
    assert_eq!(
        locations.len(),
        locations
            .iter()
            .map(Value::to_string)
            .collect::<HashSet<_>>()
            .len()
    );
    assert!(locations.iter().any(|location| location["uri"] == main));
    assert!(
        locations
            .iter()
            .any(|location| location["uri"] == path_to_file_uri(&root.join("one/src/relay.rils")))
    );
    assert!(
        locations
            .iter()
            .all(|location| !location["uri"].as_str().unwrap().contains("/two/")),
        "{references}"
    );
}

#[test]
fn edits_retarget_exports_without_changing_project_ids_or_crossing_projects() {
    let (mut server, _client, root) = workspace();
    server.load_workspace().unwrap();
    let ids = server
        .projects
        .iter()
        .map(|project| {
            server
                .compilation
                .project_id(&project_session_name(project))
                .unwrap()
        })
        .collect::<Vec<_>>();
    let main = path_to_file_uri(&root.join("one/src/main.rils"));
    let api = path_to_file_uri(&root.join("one/src/api.rils"));
    let origin = path_to_file_uri(&root.join("one/src/origin.rils"));
    server
        .update_document(
            api.clone(),
            include_str!("../fixtures/reexports/retarget.rils").into(),
        )
        .unwrap();
    let target = server
        .definition(&at(&server, &main, "calculate(41)"), true)
        .unwrap();
    assert_eq!(
        target["range"]["start"],
        at(&server, &origin, "replacement")["position"]
    );
    server
        .update_document(
            api.clone(),
            include_str!("../fixtures/reexports/invalid_edit.rils").into(),
        )
        .unwrap();
    assert_eq!(
        server
            .definition(&at(&server, &main, "calculate(41)"), true)
            .unwrap(),
        target
    );
    assert!(
        server.documents[&api]
            .analysis
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("parse error")
    );
    for (project, id) in server.projects.iter().zip(ids) {
        assert_eq!(
            server
                .compilation
                .project_id(&project_session_name(project)),
            Some(id)
        );
    }
    let other_main = path_to_file_uri(&root.join("two/src/main.rils"));
    assert_eq!(
        server
            .definition(&at(&server, &other_main, "calculate(41)"), true)
            .unwrap()["uri"],
        path_to_file_uri(&root.join("two/src/origin.rils"))
    );
    server
        .update_document(
            api.clone(),
            include_str!("../fixtures/reexports/private_export.rils").into(),
        )
        .unwrap();
    let source = server.documents[&api].source_id;
    assert!(
        server.documents[&api]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .iter()
            .any(|error| error.span.source == source
                && error.message.contains("cannot resolve public re-export"))
    );
}
