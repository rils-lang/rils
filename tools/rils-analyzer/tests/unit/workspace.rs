use super::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/workspace")
        .join(name)
}

#[test]
fn workspace_projects_index_nested_projects_without_treating_package_paths_as_modules() {
    let projects = workspace_projects(&fixture("loose")).unwrap();
    assert_eq!(projects.len(), 2);
    assert!(projects[0].module("root").is_some());
    assert!(projects[1].module("behaviour").is_some());
}

#[test]
fn workspace_projects_keep_good_projects_after_root_and_manifest_failures() {
    let load = workspace::workspace_projects_with_language(&fixture("mixed"), None).unwrap();
    let names = load.projects.iter().map(Project::name).collect::<Vec<_>>();
    assert_eq!(names, ["alpha", "beta"]);
    assert!(
        load.errors
            .iter()
            .any(|error| error.contains("legacy workspace root"))
    );
    assert!(load.errors.iter().any(|error| error.contains("broken")));
}

#[test]
fn scan_errors_preserve_results_and_allow_other_directories() {
    let root = fixture("mixed");
    let mut manifests = Vec::new();
    let mut errors = Vec::new();
    // A file produces a deterministic I/O failure without changing permissions.
    workspace::collect_nested_project_manifests(
        &root.join("alpha/rils.toml"),
        &mut manifests,
        &mut errors,
    );
    workspace::collect_nested_project_manifests(&root, &mut manifests, &mut errors);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("alpha"));
    assert_eq!(manifests.len(), 3);
}

#[test]
fn equivalent_language_package_paths_are_not_discovered_as_user_projects() {
    let root = fixture("loose");
    let equivalent = root.join("com.rils-lang.rils-for-unity/..");
    let load = workspace::workspace_projects_with_language(&equivalent, Some(&root)).unwrap();
    assert!(load.projects.is_empty());
    assert!(load.errors.is_empty());
}

#[test]
fn repository_workspace_discovers_example_projects_after_legacy_scan_errors() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    let load = workspace::workspace_projects_with_language(repository, None).unwrap();
    for name in ["task_board", "telemetry_pipeline"] {
        assert!(load.projects.iter().any(|project| project.name() == name));
    }
}

#[test]
fn opening_base64_entry_loads_its_project_and_preserves_buffer_contents() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/base64/src");
    let main = root.join("main.rils");
    let codec = root.join("codec.rils");
    let main_uri = path_to_file_uri(&main);
    let codec_uri = path_to_file_uri(&codec);
    let entry = fs::read_to_string(&main).unwrap();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    let initialization = json!({});
    server.load_projects(&initialization).unwrap();
    server.load_host_manifests(&initialization).unwrap();
    server.load_workspace().unwrap();
    // A sibling may already have unsaved edits when the project is discovered.
    let overlay = fs::read_to_string(&codec)
        .unwrap()
        .replace("fn standard()", "fn edited_standard()");
    server.update_document(codec_uri.clone(), overlay).unwrap();
    let source = server.documents[&codec_uri].source_id;
    let entry = entry.replace("standard", "edited_standard");
    server
        .handle_notification(Notification::new(
            "textDocument/didOpen".into(),
            json!({"textDocument":{"uri": main_uri, "text": entry}}),
        ))
        .unwrap();
    assert_eq!(server.documents[&codec_uri].source_id, source);
    let result = server.documents[&main_uri].analysis.as_ref().unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    for (needle, signature) in [
        ("Padding", "pub enum Padding"),
        ("edited_standard", "pub fn edited_standard() -> Base64"),
        ("data_url", "let data_url: codec::Base64"),
    ] {
        let [line, character] = position(&entry, entry.find(needle).unwrap() + 1);
        let params = json!({"textDocument":{"uri":main_uri},"position":{ "line":line, "character":character }});
        let hover = server.hover(&params).unwrap();
        assert!(
            hover["contents"]["value"]
                .as_str()
                .unwrap()
                .contains(signature),
            "{hover}"
        );
        if needle != "data_url" {
            assert_eq!(server.definition(&params, true).unwrap()["uri"], codec_uri);
        }
    }
    server
        .update_document(
            main_uri.clone(),
            entry.replace("let data_url =", "let data_url: i32 ="),
        )
        .unwrap();
    assert!(
        server.documents[&main_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.message.contains("i32") && d.message.contains("Base64"))
    );
}
