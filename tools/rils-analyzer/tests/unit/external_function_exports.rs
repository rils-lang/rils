use super::*;

#[test]
fn external_function_exports_share_editor_signatures_and_reference_identity() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/external_function_exports");
    let (connection, _client) = Connection::memory();
    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "host::increment",
            FunctionSignature::fixed(vec![Type::I32], Type::I32),
            "host::numbers",
        )
        .unwrap();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::with_loose(contract.clone()),
        projects: vec![Project::from_file(root.join("rils.toml")).unwrap()],
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    let id = server
        .compilation
        .register_project(project_session_name(&server.projects[0]));
    server.hosts.projects.insert(id, contract);
    server.load_workspace().unwrap();
    let unrelated = "file:///unrelated-external-exports.rils";
    server
        .update_document(
            unrelated.into(),
            include_str!("../fixtures/external_function_exports/src/api.rils").into(),
        )
        .unwrap();
    for document in server.documents.values() {
        assert!(
            document.analysis.as_ref().unwrap().diagnostics.is_empty(),
            "{:?}",
            document.analysis
        );
    }
    let uri = path_to_file_uri(&root.join("src/main.rils"));
    let document = &server.documents[&uri];
    let text = &document.text;
    let at = |offset| {
        let [line, character] = position(text, offset);
        json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
    };
    for (call, parameter) in [
        ("exists(", "string"),
        ("next(", "i32"),
        ("saved(", "string"),
    ] {
        let start = text.find(call).unwrap();
        let help = server.signature_help(&at(start + call.len())).unwrap();
        assert!(
            help["signatures"][0]["label"]
                .as_str()
                .is_some_and(|label| label.contains(parameter)),
            "{call}: {help}"
        );
        if call != "saved(" {
            assert!(
                server.definition(&at(start + 1), true).unwrap().is_null(),
                "external functions without source must not invent a definition"
            );
            let hover = server.hover(&at(start + 1)).unwrap();
            assert!(
                hover["contents"]["value"]
                    .as_str()
                    .is_some_and(|text| text.contains(parameter)),
                "{hover}"
            );
            let references = server.references(&at(start + 1)).unwrap();
            let references = references.as_array().unwrap();
            assert!(
                references
                    .iter()
                    .all(|location| location["uri"] != unrelated),
                "{references:?}"
            );
            assert!(references.iter().any(|location| location["uri"] == path_to_file_uri(&root.join("src/api.rils"))), "{references:?}");
            assert!(
                references.iter().any(|location| location["uri"] == uri),
                "{references:?}"
            );
        }
    }
    let names = document
        .analysis
        .as_ref()
        .unwrap()
        .visible_names(document.source_id, text.len() - 1);
    for name in ["exists", "next"] {
        assert!(
            names.iter().any(|item| item.name == name
                && matches!(item.inferred_type, Some(Type::Function { .. }))),
            "{names:?}"
        );
    }
}
