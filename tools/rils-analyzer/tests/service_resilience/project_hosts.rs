use super::{Client, FunctionSignature, HostContract, Scratch, Type};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/project_hosts")
}

fn uri(path: &Path) -> String {
    let normalized = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path = normalized.to_string_lossy().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn contract(id: u64, ty: Type, variant: &str) -> HostContract {
    let mut contract = HostContract::new();
    contract
        .register_function(
            id,
            "host::convert",
            FunctionSignature::fixed(vec![ty.clone()], ty),
            "host",
        )
        .unwrap();
    contract
        .register_function(
            id + 1,
            format!("host::only_{variant}"),
            FunctionSignature::fixed(vec![], Type::Unit),
            "host",
        )
        .unwrap();
    contract
        .register_enum_type(
            "host::Mode",
            rils_frontend::IntegerType::I32,
            false,
            [(variant.to_owned(), id as u128)],
        )
        .unwrap();
    contract
}

fn write_contract(path: &Path, contract: &HostContract) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contract.to_manifest_bytes().unwrap()).unwrap();
}

fn workspace() -> Scratch {
    let mut scratch = Scratch::new();
    scratch.0 = scratch.0.canonicalize().unwrap();
    for (name, ty, id) in [("one", Type::I32, 101), ("two", Type::Bool, 201)] {
        let root = scratch.0.join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        for file in ["rils.toml", "src/main.rils", "src/api.rils"] {
            fs::copy(fixtures().join(name).join(file), root.join(file)).unwrap();
        }
        write_contract(
            &root.join(".rils/manifest/host.rilhm"),
            &contract(id, ty, name),
        );
    }
    scratch
}

fn start(root: &Path, options: Value) -> Client {
    let mut client = Client::start(
        json!({"capabilities":{},
            "workspaceFolders": [
                {"name":"one", "uri":uri(&root.join("one"))},
                {"name":"two", "uri":uri(&root.join("two"))}
            ], "initializationOptions":options
        }),
        None,
    );
    client.open_healthy();
    client.assert_healthy();
    client
}

fn at(uri: &str, line: u32, character: usize) -> Value {
    json!({"textDocument":{"uri":uri}, "position":{"line":line,"character":character}})
}

fn query(client: &mut Client, uri: &str, fixture: &str, method: &str) -> Value {
    let text = fs::read_to_string(fixtures().join(fixture)).unwrap();
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument":{
            "uri":uri, "languageId":"rils", "version":1, "text":text
        }}),
    );
    client.request(method, at(uri, 0, text.trim_end().len()))["result"].clone()
}

fn signature(client: &mut Client, root: &Path, project: &str) -> String {
    let main = root.join(project).join("src/main.rils");
    let text = fs::read_to_string(&main).unwrap();
    let line = text.lines().nth(1).unwrap();
    let result = client.request(
        "textDocument/signatureHelp",
        at(&uri(&main), 1, line.find("select(").unwrap() + 7),
    );
    result["result"]["signatures"][0]["label"]
        .as_str()
        .unwrap_or_else(|| panic!("{result}"))
        .to_owned()
}

fn assert_diagnostics(client: &Client, document: &str, empty: bool) {
    let diagnostics = client
        .notifications
        .iter()
        .rev()
        .find(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == document
        })
        .unwrap_or_else(|| panic!("no diagnostics for {document}"));
    assert_eq!(
        diagnostics["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty(),
        empty,
        "{diagnostics}"
    );
}

#[test]
fn project_hosts_isolate_analysis_exports_queries_and_recovery() {
    let scratch = workspace();
    let loose = scratch.0.join("loose.rilhm");
    write_contract(&loose, &contract(301, Type::String, "loose"));
    let mut client = start(&scratch.0, json!({"hostManifestPaths":[loose]}));
    // Startup indexes closed files; a refresh publishes their diagnostics too.
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    client.assert_healthy();
    assert!(
        !client
            .notifications
            .iter()
            .any(|message| message["method"] == "window/showMessage"),
        "{:?}",
        client.notifications
    );
    for (name, ty, other) in [("one", "i32", "two"), ("two", "bool", "one")] {
        let main = uri(&scratch.0.join(name).join("src/main.rils"));
        assert!(signature(&mut client, &scratch.0, name).contains(ty));
        assert_diagnostics(&client, &main, true);
        let text = fs::read_to_string(scratch.0.join(name).join("src/main.rils")).unwrap();
        let line = text.lines().nth(1).unwrap();
        let hover = client.request(
            "textDocument/hover",
            at(&main, 1, line.find("select").unwrap() + 1),
        );
        assert!(hover["result"].to_string().contains(ty), "{hover}");
        // These files are deliberately absent from the initial project scan.
        let new_file = uri(&scratch.0.join(name).join("src/new.rils"));
        let members = query(
            &mut client,
            &new_file,
            "module.rils",
            "textDocument/completion",
        )
        .to_string();
        assert!(members.contains(&format!("only_{name}")), "{members}");
        assert!(
            !members.contains(&format!("only_{other}")) && !members.contains("only_loose"),
            "{members}"
        );
        let variants = query(
            &mut client,
            &new_file,
            "enum.rils",
            "textDocument/completion",
        )
        .to_string();
        assert!(
            variants.contains(&format!("\"label\":\"{name}\"")),
            "{variants}"
        );
        assert!(
            !variants.contains(&format!("\"label\":\"{other}\"")),
            "{variants}"
        );
        let recovered = query(
            &mut client,
            &new_file,
            "incomplete.rils",
            "textDocument/signatureHelp",
        );
        assert!(
            recovered["signatures"][0]["label"]
                .as_str()
                .is_some_and(|label| label.contains(ty)),
            "{recovered}"
        );
    }
    for document in ["untitled:hosts", "file:///outside-project/hosts.rils"] {
        let members = query(
            &mut client,
            document,
            "module.rils",
            "textDocument/completion",
        )
        .to_string();
        assert!(
            members.contains("only_loose")
                && !members.contains("only_one")
                && !members.contains("only_two"),
            "{members}"
        );
    }
    // The shared language package must not inherit a consumer's host environment.
    let language = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/rils_builtins/stdlib")
        .canonicalize()
        .unwrap()
        .join("__host_probe.rils");
    let members = query(
        &mut client,
        &uri(&language),
        "module.rils",
        "textDocument/completion",
    )
    .to_string();
    assert!(!members.contains("only_"), "{members}");
    client.shutdown();
}

#[test]
fn project_hosts_reload_independently_and_rediscover_added_removed_and_configured_files() {
    let scratch = workspace();
    let mut client = start(&scratch.0, json!({}));
    let one = scratch.0.join("one");
    let two = scratch.0.join("two");
    write_contract(
        &one.join(".rils/manifest/host.rilhm"),
        &contract(101, Type::String, "one"),
    );
    fs::write(two.join(".rils/manifest/host.rilhm"), b"broken manifest").unwrap();
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    assert!(signature(&mut client, &scratch.0, "one").contains("string"));
    assert!(signature(&mut client, &scratch.0, "two").contains("bool"));
    assert_diagnostics(&client, &uri(&one.join("src/main.rils")), false);
    assert_diagnostics(&client, &uri(&two.join("src/main.rils")), true);
    assert!(
        client
            .notifications
            .iter()
            .any(|message| message["method"] == "window/showMessage"
                && message.to_string().contains("invalid host manifest"))
    );
    write_contract(
        &two.join(".rils/manifest/host.rilhm"),
        &contract(201, Type::I32, "two"),
    );
    let mut extra = HostContract::new();
    extra
        .register_function(
            901,
            "host::added",
            FunctionSignature::fixed(vec![], Type::Unit),
            "host",
        )
        .unwrap();
    let extra_path = one.join(".rils/manifest/extra.rilhm");
    write_contract(&extra_path, &extra);
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    assert!(signature(&mut client, &scratch.0, "two").contains("i32"));
    let probe = uri(&one.join("src/probe.rils"));
    assert!(
        query(
            &mut client,
            &probe,
            "module.rils",
            "textDocument/completion"
        )
        .to_string()
        .contains("added")
    );
    fs::remove_file(extra_path).unwrap();
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    assert!(
        !query(
            &mut client,
            &probe,
            "module.rils",
            "textDocument/completion"
        )
        .to_string()
        .contains("added")
    );
    write_contract(
        &one.join("selected.rilhm"),
        &contract(401, Type::Bool, "selected"),
    );
    fs::copy(fixtures().join("configured.toml"), one.join("rils.toml")).unwrap();
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    assert!(signature(&mut client, &scratch.0, "one").contains("bool"));
    let members = query(
        &mut client,
        &probe,
        "module.rils",
        "textDocument/completion",
    )
    .to_string();
    assert!(
        members.contains("only_selected") && !members.contains("only_one"),
        "{members}"
    );
    client.shutdown();
}

#[test]
fn project_hosts_overrides_and_malformed_selections_never_become_global() {
    let scratch = workspace();
    let selected = scratch.0.join("external.rilhm");
    write_contract(&selected, &contract(401, Type::String, "external"));
    let one = uri(&scratch.0.join("one"));
    let mut client = start(
        &scratch.0,
        json!({"hostManifestProjects":[
            {"projectUri":one,"hostManifestPaths":[selected]}
        ]}),
    );
    assert!(signature(&mut client, &scratch.0, "one").contains("string"));
    assert!(signature(&mut client, &scratch.0, "two").contains("bool"));
    for invalid in [
        json!([{"projectUri":"untitled:bad","hostManifestPaths":[]}]),
        json!([{"projectUri":uri(&scratch.0.join("missing")),"hostManifestPaths":[]}]),
        json!([{"projectUri":one,"hostManifestPaths":[]},{"projectUri":one,"hostManifestPaths":[]}]),
        json!([{"projectUri":one,"hostManifestPaths":[42]}]),
    ] {
        client.notify(
            "rils/hostManifestChanged",
            json!({"hostManifestProjects":invalid,"hostManifestPaths":[selected]}),
        );
        assert!(signature(&mut client, &scratch.0, "one").contains("string"));
        let loose = query(
            &mut client,
            "untitled:scope",
            "module.rils",
            "textDocument/completion",
        )
        .to_string();
        assert!(
            !loose.contains("only_external"),
            "malformed configuration partially applied: {loose}"
        );
    }
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[{"projectUri":one,"hostManifestPaths":[]}]}),
    );
    let members = query(
        &mut client,
        &uri(&scratch.0.join("one/src/probe.rils")),
        "module.rils",
        "textDocument/completion",
    )
    .to_string();
    assert!(!members.contains("convert"), "{members}");
    client.notify(
        "rils/hostManifestChanged",
        json!({"hostManifestProjects":[]}),
    );
    assert!(signature(&mut client, &scratch.0, "one").contains("i32"));
    client.shutdown();
}

#[test]
fn project_hosts_nested_projects_keep_their_own_contract_after_startup_fragment_failure() {
    let scratch = workspace();
    let parent = scratch.0.join("parent.rilhm");
    write_contract(&parent, &contract(501, Type::String, "parent"));
    fs::write(scratch.0.join("one/.rils/manifest/broken.rilhm"), b"bad").unwrap();
    let mut client = Client::start(
        json!({"capabilities":{}, "rootUri":uri(&scratch.0),
            "initializationOptions":{"hostManifestProjects":[
                {"projectUri":uri(&scratch.0), "hostManifestPaths":[parent]}
            ]}
        }),
        None,
    );
    assert!(signature(&mut client, &scratch.0, "one").contains("i32"));
    assert!(signature(&mut client, &scratch.0, "two").contains("bool"));
    let members = query(
        &mut client,
        &uri(&scratch.0.join("new.rils")),
        "module.rils",
        "textDocument/completion",
    )
    .to_string();
    assert!(
        members.contains("only_parent")
            && !members.contains("only_one")
            && !members.contains("only_two"),
        "{members}"
    );
    let members = query(
        &mut client,
        &uri(&scratch.0.join("one/src/new.rils")),
        "module.rils",
        "textDocument/completion",
    )
    .to_string();
    assert!(
        members.contains("only_one") && !members.contains("only_parent"),
        "{members}"
    );
    assert!(
        client
            .notifications
            .iter()
            .any(|message| message["method"] == "window/showMessage"
                && message.to_string().contains("broken.rilhm"))
    );
    client.shutdown();
}
