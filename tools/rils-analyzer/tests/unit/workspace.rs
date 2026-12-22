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
    assert!(projects[0].contains_source_file(fixture("loose").join("root.rils")));
    assert!(projects[1].contains_source_file(
        fixture("loose").join("com.rils-lang.rils-for-unity/src/behaviour.rils")
    ));
}

#[test]
fn workspace_projects_keep_good_projects_after_root_and_manifest_failures() {
    let load = workspace::discover_workspace_projects(&fixture("mixed")).unwrap();
    let names = load.projects.iter().map(Project::name).collect::<Vec<_>>();
    assert!(names.contains(&"alpha"));
    assert!(names.contains(&"beta"));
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
fn repository_workspace_discovers_example_projects_after_legacy_scan_errors() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    let load = workspace::discover_workspace_projects(repository).unwrap();
    for name in ["base64", "cli", "color", "json", "minigrep", "toml"] {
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

#[test]
fn workspace_loads_dependency_contributed_host_manifests() {
    fn copy_dir(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let ty = entry.file_type().unwrap();
            let target = dst.join(entry.file_name());
            if ty.is_dir() {
                copy_dir(&entry.path(), &target);
            } else if ty.is_file() {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    let temp_root =
        std::env::temp_dir().join(format!("rils_analyzer_ext_pkg_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_root);
    copy_dir(&fixture("extension_package"), &temp_root);

    let manifest_dir = temp_root.join("packages/ext_calc/manifest");
    fs::create_dir_all(&manifest_dir).unwrap();
    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "ext_calc_native::add_raw",
            rils_frontend::FunctionSignature::fixed(
                vec![
                    rils_frontend::types::Type::I32,
                    rils_frontend::types::Type::I32,
                ],
                rils_frontend::types::Type::I32,
            ),
            "ext::calc",
        )
        .unwrap();
    fs::write(
        manifest_dir.join("ext_calc.rilshm"),
        contract.to_manifest_bytes().unwrap(),
    )
    .unwrap();

    let root_uri = path_to_file_uri(&temp_root);
    let main_path = temp_root.join("src/main.rils");
    let wrapper_path = temp_root.join("packages/ext_calc/src/wrapper.rils");
    let main_uri = path_to_file_uri(&main_path);
    let wrapper_uri = path_to_file_uri(&wrapper_path);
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
    let initialization = json!({ "rootUri": root_uri });
    server.load_projects(&initialization).unwrap();
    server.load_host_manifests(&initialization).unwrap();
    server.load_workspace().unwrap();

    let main_analysis = server.documents[&main_uri].analysis.as_ref().unwrap();
    assert!(
        main_analysis.diagnostics.is_empty(),
        "main diagnostics: {:?}",
        main_analysis.diagnostics
    );
    let wrapper_analysis = server.documents[&wrapper_uri].analysis.as_ref().unwrap();
    assert!(
        wrapper_analysis.diagnostics.is_empty(),
        "wrapper diagnostics: {:?}",
        wrapper_analysis.diagnostics
    );

    let wrapper_text = fs::read_to_string(&wrapper_path).unwrap();
    let [line, character] = position(&wrapper_text, wrapper_text.find("add_raw").unwrap() + 1);
    let hover = server
        .hover(&json!({
            "textDocument": { "uri": wrapper_uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    let hover_text = hover["contents"]["value"].as_str().unwrap_or_default();
    assert!(
        hover_text.contains("add_raw") && hover_text.contains("i32"),
        "expected host function hover from dependency manifest, got {hover}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn monorepo_loads_lazily_and_loose_file_edits_stay_single_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    let root_uri = path_to_file_uri(repository);
    let (connection, client) = Connection::memory();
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
    let initialization = json!({ "rootUri": root_uri });
    server.load_projects(&initialization).unwrap();
    server.load_host_manifests(&initialization).unwrap();
    server.load_workspace().unwrap();

    // Large multi-project repositories must NOT eagerly load every fixture project or loose file.
    assert!(
        server.documents.is_empty(),
        "monorepo startup should defer loading unopened projects, loaded {} docs",
        server.documents.len()
    );

    // Opening and editing a loose file (`examples/hello.rils`) must analyze only that file.
    let hello_path = repository.join("examples/hello.rils");
    let hello_uri = path_to_file_uri(&hello_path);
    let hello_text = fs::read_to_string(&hello_path).unwrap();
    server
        .handle_notification(Notification::new(
            "textDocument/didOpen".into(),
            json!({
                "textDocument": { "uri": hello_uri, "version": 1, "text": hello_text }
            }),
        ))
        .unwrap();
    assert_eq!(server.documents.len(), 1);
    while client.receiver.try_recv().is_ok() {}

    server
        .handle_notification(Notification::new(
            "textDocument/didChange".into(),
            json!({
                "textDocument": { "uri": hello_uri, "version": 2 },
                "contentChanges": [{ "text": format!("{hello_text}\n// single-file edit\n") }]
            }),
        ))
        .unwrap();
    let mut diag_uris = Vec::new();
    while let Ok(Message::Notification(note)) = client.receiver.try_recv() {
        if note.method == "textDocument/publishDiagnostics"
            && let Some(uri) = note.params["uri"].as_str()
        {
            diag_uris.push(uri.to_owned());
        }
    }
    assert_eq!(
        diag_uris,
        vec![hello_uri.clone()],
        "loose file edit must publish diagnostics only for the edited file"
    );

    // Opening a nested configured project (`examples/base64`) lazily loads only that project.
    let codec_path = repository.join("examples/base64/src/codec.rils");
    let codec_uri = path_to_file_uri(&codec_path);
    let codec_text = fs::read_to_string(&codec_path).unwrap();
    server
        .handle_notification(Notification::new(
            "textDocument/didOpen".into(),
            json!({
                "textDocument": { "uri": codec_uri, "version": 1, "text": codec_text }
            }),
        ))
        .unwrap();
    // hello.rils + base64's 3 files (main, codec, vectors)
    assert_eq!(server.documents.len(), 4);
    assert!(
        server.documents[&codec_uri]
            .analysis
            .as_ref()
            .unwrap()
            .diagnostics
            .is_empty()
    );
}
