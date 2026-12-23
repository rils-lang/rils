use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use lsp_server::Connection;
use serde_json::{Value, json};

use crate::{
    CompilationSession, HostContexts, Project, Server, analysis, offset, path_to_file_uri, position,
};

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).unwrap();
        }
    }
}

fn load_fixture_project_server() -> (std::path::PathBuf, Server, Connection, String, String) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("rils-analyzer-refactor-{}-{nonce}", process::id()));
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/workspace_symbol_rename");
    copy_dir_recursive(&fixture, &dir);

    let project = Project::from_file(dir.join("rils.toml")).unwrap();
    let models_uri = path_to_file_uri(&dir.join("src/models.rils"));
    let main_uri = path_to_file_uri(&dir.join("src/main.rils"));

    let (connection, peer) = Connection::memory();
    let mut server = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: vec![project],
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server.load_workspace().unwrap();
    (dir, server, peer, models_uri, main_uri)
}

fn position_of(text: &str, needle: &str, occurrence: usize) -> [u32; 2] {
    let mut start = 0;
    for _ in 0..=occurrence {
        let found = text[start..]
            .find(needle)
            .unwrap_or_else(|| panic!("could not find `{needle}` in:\n{text}"));
        start += found + needle.len();
    }
    let byte_offset = start - needle.len();
    position(text, byte_offset)
}

fn apply_workspace_edit(server: &Server, edit: &Value) -> BTreeMap<String, String> {
    let changes = edit["changes"]
        .as_object()
        .expect("WorkspaceEdit must have `changes` object");
    let mut updated = BTreeMap::new();
    for (uri, text_edits) in changes {
        let doc = server
            .documents
            .get(uri)
            .unwrap_or_else(|| panic!("unknown URI in WorkspaceEdit: {uri}"));
        let mut ranges = text_edits
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let start = offset(
                    &doc.text,
                    e["range"]["start"]["line"].as_u64().unwrap() as u32,
                    e["range"]["start"]["character"].as_u64().unwrap() as u32,
                );
                let end = offset(
                    &doc.text,
                    e["range"]["end"]["line"].as_u64().unwrap() as u32,
                    e["range"]["end"]["character"].as_u64().unwrap() as u32,
                );
                (start, end, e["newText"].as_str().unwrap().to_owned())
            })
            .collect::<Vec<_>>();
        // Apply from end to start so byte offsets remain valid.
        ranges.sort_by_key(|a| std::cmp::Reverse(a.0));
        let mut text = doc.text.clone();
        for (start, end, new_text) in ranges {
            text.replace_range(start..end, &new_text);
        }
        updated.insert(uri.clone(), text);
    }
    updated
}

fn verify_renamed_project_has_no_diagnostics(
    dir: &Path,
    server: &mut Server,
    updated: &BTreeMap<String, String>,
) {
    for (uri, new_text) in updated {
        server
            .open_document(uri.clone(), new_text.clone(), Some(2))
            .unwrap();
    }
    for (uri, doc) in &server.documents {
        let analyzed = analysis(doc).unwrap_or_else(|| {
            panic!("renamed document `{uri}` failed to analyze:\n{}", doc.text);
        });
        assert!(
            analyzed.diagnostics.is_empty(),
            "renamed document `{uri}` produced diagnostics {:?}\ntext:\n{}",
            analyzed.diagnostics,
            doc.text
        );
    }
    let _ = dir;
}

#[test]
fn workspace_symbols_ranks_matches_includes_containers_and_filters_locals() {
    let (dir, server, _peer, models_uri, main_uri) = load_fixture_project_server();

    let all = server.workspace_symbols(&json!({ "query": "" })).unwrap();
    let items = all.as_array().unwrap();
    let names = items
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect::<Vec<_>>();

    // Top-level & member declarations appear:
    for expected in [
        "BASE_BONUS",
        "Scorable",
        "compute_score",
        "Player",
        "hp",
        "bonus",
        "create",
        "total_hp",
        "Status",
        "Active",
        "Idle",
        "boost",
        "Boss",
        "describe_player",
        "run_demo",
    ] {
        assert!(
            names.contains(&expected),
            "missing `{expected}` in {names:?}"
        );
    }
    // Local variables & parameters MUST NOT pollute workspace/symbol:
    for excluded in ["delta", "value", "p", "b", "status", "s", "n"] {
        assert!(
            !names.contains(&excluded),
            "local/param `{excluded}` should not appear in workspace/symbol: {names:?}"
        );
    }

    // Exact match ranks ahead of prefix/substring/subsequence matches:
    let player_query = server
        .workspace_symbols(&json!({ "query": "player" }))
        .unwrap();
    let player_items = player_query.as_array().unwrap();
    assert_eq!(player_items[0]["name"].as_str(), Some("Player"));
    assert_eq!(
        player_items[0]["location"]["uri"].as_str(),
        Some(models_uri.as_str())
    );
    assert_eq!(player_items[0]["containerName"].as_str(), Some("models"));
    assert!(
        player_items
            .iter()
            .any(|item| item["name"] == "describe_player" && item["location"]["uri"] == main_uri),
        "{player_items:?}"
    );

    // Qualified container query works (`Player::total_hp`):
    let qualified = server
        .workspace_symbols(&json!({ "query": "Player::total" }))
        .unwrap();
    assert!(
        qualified
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "total_hp" && item["containerName"] == "Player"),
        "{qualified}"
    );

    // Fuzzy subsequence query works (`cscore` -> `compute_score`):
    let fuzzy = server
        .workspace_symbols(&json!({ "query": "cscore" }))
        .unwrap();
    assert!(
        fuzzy
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "compute_score"),
        "{fuzzy}"
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_updates_cross_file_type_and_preserves_zero_diagnostics() {
    let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
    let main_text = server.documents[&main_uri].text.clone();
    // Cursor on `Player` in `main.rils` (`Player::create(5)`).
    let pos = position_of(&main_text, "Player", 2);

    let prepared = server
        .prepare_rename(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": pos[0], "character": pos[1] }
        }))
        .unwrap();
    assert_eq!(prepared["placeholder"].as_str(), Some("Player"));

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": pos[0], "character": pos[1] },
            "newName": "Hero"
        }))
        .unwrap();

    let updated = apply_workspace_edit(&server, &edit);
    assert!(updated.contains_key(&models_uri), "{edit}");
    assert!(updated.contains_key(&main_uri), "{edit}");
    assert!(updated[&models_uri].contains("pub struct Hero"));
    assert!(updated[&models_uri].contains("impl Hero"));
    assert!(updated[&models_uri].contains("impl Scorable for Hero"));
    assert!(updated[&main_uri].contains("Hero::create(5)"));
    assert!(updated[&main_uri].contains("Hero { hp, bonus }"));

    verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_cross_file_function_preserves_use_alias() {
    let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
    let models_text = server.documents[&models_uri].text.clone();
    let pos = position_of(&models_text, "boost", 0);

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": models_uri },
            "position": { "line": pos[0], "character": pos[1] },
            "newName": "amplify"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    assert!(updated[&models_uri].contains("pub fn amplify("));
    // Original import segment renamed, alias `as apply_boost` and its call site untouched!
    assert!(
        updated[&main_uri].contains("amplify as apply_boost"),
        "{}",
        updated[&main_uri]
    );
    assert!(
        updated[&main_uri].contains("apply_boost(s)"),
        "{}",
        updated[&main_uri]
    );

    verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_respects_shadowed_local_variables_independently() {
    let (dir, mut server, _peer, models_uri, _main_uri) = load_fixture_project_server();
    let models_text = server.documents[&models_uri].text.clone();
    // Occurrence 0 is outer `let delta = value + 1;`; occurrence 1 is inner `let delta = delta * 2;`.
    let inner_pos = position_of(&models_text, "delta", 1);

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": models_uri },
            "position": { "line": inner_pos[0], "character": inner_pos[1] },
            "newName": "doubled"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    assert_eq!(updated.len(), 1);
    let text = &updated[&models_uri];
    assert!(text.contains("let delta = value + 1;"), "{text}");
    assert!(text.contains("let doubled = delta * 2;"), "{text}");
    assert!(text.lines().any(|line| line == "        doubled"), "{text}");

    verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn same_scope_let_shadowing_keeps_distinct_hover_and_rename_identities() {
    let text = concat!(
        "fn demo(a: i32) -> usize {\n",
        "    let a = a + 1;\n",
        "    let a = format!(\"{}\", a);\n",
        "    let a = \"aa\";\n",
        "    a.len()\n",
        "}\n",
    );
    let uri = "file:///same-scope-shadowing.rils".to_owned();
    let (connection, _peer) = Connection::memory();
    let mut compilation = CompilationSession::default();
    let source_id = compilation.sources_mut().set_source(&uri, text);
    let mut documents = std::collections::HashMap::new();
    documents.insert(
        uri.clone(),
        crate::Document {
            version: None,
            editor: Default::default(),
            source_id,
            text: text.into(),
            analysis: rils_frontend::analyze_with_host_and_source_id_and_external_exports(
                text,
                source_id,
                &rils_host::HostContract::new(),
                &std::collections::HashMap::new(),
            )
            .map(std::sync::Arc::new),
        },
    );
    let server = Server {
        connection,
        documents,
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation,
        next_source_id: source_id.0 + 1,
    };
    let errors = &server.documents[&uri]
        .analysis
        .as_ref()
        .unwrap()
        .diagnostics;
    assert!(errors.is_empty(), "{errors:?}");

    let first_let_a = position_of(text, "let a = a + 1", 0);
    let hover_i32 = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": first_let_a[0], "character": first_let_a[1] + 4 }
        }))
        .unwrap();
    assert!(
        hover_i32["contents"]["value"]
            .as_str()
            .unwrap_or_default()
            .contains("i32"),
        "{hover_i32}"
    );

    let last_let_a = position_of(text, "let a = \"aa\"", 0);
    let hover_str = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": last_let_a[0], "character": last_let_a[1] + 4 }
        }))
        .unwrap();
    assert!(
        hover_str["contents"]["value"]
            .as_str()
            .unwrap_or_default()
            .contains("&str"),
        "{hover_str}"
    );

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": last_let_a[0], "character": last_let_a[1] + 4 },
            "newName": "label"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    let result = &updated[&uri];
    assert!(result.contains("fn demo(a: i32) -> usize {"), "{result}");
    assert!(result.contains("let a = a + 1;"), "{result}");
    assert!(result.contains("let a = format!(\"{}\", a);"), "{result}");
    assert!(result.contains("let label = \"aa\";"), "{result}");
    assert!(result.contains("label.len()"), "{result}");
}

#[test]
fn rename_cross_file_inherent_method_and_user_trait_method() {
    // 1. Rename inherent method `total_hp` from its call site in `main.rils`.
    {
        let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
        let main_text = server.documents[&main_uri].text.clone();
        let pos = position_of(&main_text, "total_hp", 0);

        let edit = server
            .rename(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": pos[0], "character": pos[1] },
                "newName": "effective_hp"
            }))
            .unwrap();
        let updated = apply_workspace_edit(&server, &edit);
        assert!(updated[&models_uri].contains("fn effective_hp(&self)"));
        assert!(updated[&models_uri].contains("self.effective_hp()"));
        assert!(updated[&main_uri].contains("p.effective_hp()"));

        verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
        fs::remove_dir_all(&dir).unwrap();
    }

    // 2. Rename user trait method `compute_score` from `impl Scorable for Boss` in `main.rils`:
    //    must update `trait Scorable`, `impl Scorable for Player`, `impl Scorable for Boss`,
    //    and both call sites!
    {
        let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
        let main_text = server.documents[&main_uri].text.clone();
        let pos = position_of(&main_text, "compute_score", 0);

        let edit = server
            .rename(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": pos[0], "character": pos[1] },
                "newName": "evaluate"
            }))
            .unwrap();
        let updated = apply_workspace_edit(&server, &edit);
        assert!(
            updated[&models_uri].contains("fn evaluate(&self) -> i32;"),
            "{}",
            updated[&models_uri]
        );
        assert!(
            updated[&models_uri].contains("fn evaluate(&self) -> i32 {"),
            "{}",
            updated[&models_uri]
        );
        assert!(
            updated[&main_uri].contains("p.evaluate() + b.evaluate()"),
            "{}",
            updated[&main_uri]
        );

        verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn rename_struct_field_expands_shorthand_record_pattern() {
    let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
    let models_text = server.documents[&models_uri].text.clone();
    // Cursor on `pub hp: i32` in `struct Player`.
    let pos = position_of(&models_text, "hp", 0);

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": models_uri },
            "position": { "line": pos[0], "character": pos[1] },
            "newName": "health"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    assert!(
        updated[&models_uri].contains("pub health: i32,"),
        "{}",
        updated[&models_uri]
    );
    assert!(
        updated[&models_uri].contains("health: hp,"),
        "{}",
        updated[&models_uri]
    );
    assert!(
        updated[&models_uri].contains("self.health + self.bonus"),
        "{}",
        updated[&models_uri]
    );
    // Shorthand `Player { hp, bonus }` expands to `Player { health: hp, bonus }` while `p.hp` becomes `p.health`!
    assert!(
        updated[&main_uri].contains("Player { health: hp, bonus } => hp + bonus + p.health"),
        "{}",
        updated[&main_uri]
    );

    verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_rejects_keywords_invalid_identifiers_builtins_and_builtin_trait_methods() {
    let (dir, server, _peer, models_uri, _main_uri) = load_fixture_project_server();
    let models_text = server.documents[&models_uri].text.clone();
    let player_pos = position_of(&models_text, "Player", 0);

    for bad_name in ["", "fn", "struct", "123abc", "a b", "_", "self", "Self"] {
        assert!(
            server
                .rename(&json!({
                    "textDocument": { "uri": models_uri },
                    "position": { "line": player_pos[0], "character": player_pos[1] },
                    "newName": bad_name
                }))
                .is_err(),
            "expected invalid rename target `{bad_name}` to be rejected"
        );
    }

    // Built-in trait method (`Default::default`) and builtin type (`i32`) must be rejected.
    let standalone_uri = "file:///builtin-rename-check.rils".to_owned();
    let standalone_text = r#"
struct Counter {
    v: i32,
}
impl Default for Counter {
    fn default() -> Counter {
        Counter { v: 0 }
    }
}
fn test() -> i32 {
    let c = Counter::default();
    c.v
}
"#;
    let (connection, _standalone_peer) = Connection::memory();
    let mut standalone = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    standalone
        .open_document(standalone_uri.clone(), standalone_text.to_owned(), Some(1))
        .unwrap();
    let default_pos = position_of(standalone_text, "default", 0);
    assert!(
        standalone
            .rename(&json!({
                "textDocument": { "uri": standalone_uri },
                "position": { "line": default_pos[0], "character": default_pos[1] },
                "newName": "make_zero"
            }))
            .is_err()
    );

    let i32_pos = position_of(standalone_text, "i32", 0);
    assert_eq!(
        standalone
            .prepare_rename(&json!({
                "textDocument": { "uri": standalone_uri },
                "position": { "line": i32_pos[0], "character": i32_pos[1] }
            }))
            .unwrap(),
        Value::Null
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_local_binding_in_shorthand_record_pattern_expands_pattern() {
    let (dir, mut server, _peer, _models_uri, main_uri) = load_fixture_project_server();
    let main_text = server.documents[&main_uri].text.clone();
    // In `Player { hp, bonus } => hp + bonus + p.hp`, occurrence 1 of `hp` is `=> hp`.
    let pos = position_of(&main_text, "hp", 1);

    let edit = server
        .rename(&json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": pos[0], "character": pos[1] },
            "newName": "local_hp"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    assert_eq!(updated.len(), 1, "{edit}");
    assert!(
        updated[&main_uri].contains("Player { hp: local_hp, bonus } => local_hp + bonus + p.hp"),
        "{}",
        updated[&main_uri]
    );

    verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_cross_file_const_enum_and_variant() {
    // 1. Rename `const BASE_BONUS` starting from its reference in `main.rils`.
    {
        let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
        let main_text = server.documents[&main_uri].text.clone();
        let pos = position_of(&main_text, "BASE_BONUS", 1);

        let edit = server
            .rename(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": pos[0], "character": pos[1] },
                "newName": "DEFAULT_BONUS"
            }))
            .unwrap();
        let updated = apply_workspace_edit(&server, &edit);
        assert!(updated[&models_uri].contains("pub const DEFAULT_BONUS: i32 = 10;"));
        assert!(updated[&models_uri].contains("bonus: DEFAULT_BONUS,"));
        assert!(updated[&main_uri].contains("DEFAULT_BONUS, Player"));
        assert!(updated[&main_uri].contains("Status::Active(DEFAULT_BONUS)"));

        verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
        fs::remove_dir_all(&dir).unwrap();
    }

    // 2. Rename `enum Status` across files.
    {
        let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
        let models_text = server.documents[&models_uri].text.clone();
        let pos = position_of(&models_text, "Status", 0);

        let edit = server
            .rename(&json!({
                "textDocument": { "uri": models_uri },
                "position": { "line": pos[0], "character": pos[1] },
                "newName": "PlayerState"
            }))
            .unwrap();
        let updated = apply_workspace_edit(&server, &edit);
        assert!(updated[&models_uri].contains("pub enum PlayerState"));
        assert!(updated[&main_uri].contains("PlayerState::Active(BASE_BONUS)"));
        assert!(updated[&main_uri].contains("PlayerState::Idle => 0"));

        verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
        fs::remove_dir_all(&dir).unwrap();
    }

    // 3. Rename `Status::Active` variant starting from its match pattern in `main.rils`.
    {
        let (dir, mut server, _peer, models_uri, main_uri) = load_fixture_project_server();
        let main_text = server.documents[&main_uri].text.clone();
        let pos = position_of(&main_text, "Active", 1);

        let edit = server
            .rename(&json!({
                "textDocument": { "uri": main_uri },
                "position": { "line": pos[0], "character": pos[1] },
                "newName": "Running"
            }))
            .unwrap();
        let updated = apply_workspace_edit(&server, &edit);
        assert!(updated[&models_uri].contains("Running(i32),"));
        assert!(updated[&main_uri].contains("Status::Running(BASE_BONUS)"));
        assert!(updated[&main_uri].contains("Status::Running(n) => n,"));

        verify_renamed_project_has_no_diagnostics(&dir, &mut server, &updated);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn rename_rejects_file_backed_module_and_dispatches_lsp_invalid_params() {
    let (dir, server, peer, models_uri, _main_uri) = load_fixture_project_server();
    let models_text = server.documents[&models_uri].text.clone();
    let player_pos = position_of(&models_text, "Player", 0);

    // End-to-end LSP `handle_request`: invalid rename returns JSON-RPC `-32602`.
    let request = lsp_server::Request {
        id: lsp_server::RequestId::from(42),
        method: "textDocument/rename".to_owned(),
        params: json!({
            "textDocument": { "uri": models_uri },
            "position": { "line": player_pos[0], "character": player_pos[1] },
            "newName": "while"
        }),
    };
    server.handle_request(request, false).unwrap();
    match peer.receiver.recv().unwrap() {
        lsp_server::Message::Response(response) => {
            assert_eq!(response.id, lsp_server::RequestId::from(42));
            let wire = serde_json::to_value(&response).unwrap();
            assert_eq!(wire["error"]["code"].as_i64(), Some(-32602), "{wire}");
        }
        other => panic!("expected response, got {other:?}"),
    }

    // End-to-end LSP `workspace/symbol` returns matching symbols.
    let ws_request = lsp_server::Request {
        id: lsp_server::RequestId::from(43),
        method: "workspace/symbol".to_owned(),
        params: json!({ "query": "BASE_BONUS" }),
    };
    server.handle_request(ws_request, false).unwrap();
    match peer.receiver.recv().unwrap() {
        lsp_server::Message::Response(response) => {
            assert_eq!(response.id, lsp_server::RequestId::from(43));
            let wire = serde_json::to_value(&response).unwrap();
            let items = wire["result"]
                .as_array()
                .expect("expected ok workspace/symbol result");
            assert_eq!(items.len(), 1, "{wire}");
            assert_eq!(items[0]["name"], "BASE_BONUS");
            assert_eq!(items[0]["kind"], 14); // LSP SymbolKind::Constant
        }
        other => panic!("expected response, got {other:?}"),
    }

    // External `mod ext;` cannot be renamed because it maps to a file on disk,
    // while inline `mod inner { ... }` can be renamed.
    let mod_uri = "file:///module-rename-check.rils".to_owned();
    let mod_text = r#"
mod ext;
mod inner {
    pub fn ping() -> i32 { 1 }
}
fn run() -> i32 {
    inner::ping()
}
"#;
    let (connection, _mod_peer) = Connection::memory();
    let mut mod_server = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    mod_server
        .open_document(mod_uri.clone(), mod_text.to_owned(), Some(1))
        .unwrap();

    let ext_pos = position_of(mod_text, "ext", 0);
    assert!(
        mod_server
            .rename(&json!({
                "textDocument": { "uri": mod_uri },
                "position": { "line": ext_pos[0], "character": ext_pos[1] },
                "newName": "other"
            }))
            .is_err()
    );

    let inner_pos = position_of(mod_text, "inner", 0);
    let inner_edit = mod_server
        .rename(&json!({
            "textDocument": { "uri": mod_uri },
            "position": { "line": inner_pos[0], "character": inner_pos[1] },
            "newName": "renamed_inner"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&mod_server, &inner_edit);
    assert!(updated[&mod_uri].contains("mod renamed_inner {"));
    assert!(updated[&mod_uri].contains("renamed_inner::ping()"));

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rename_struct_field_expands_shorthand_inside_tuple_and_array_patterns() {
    let uri = "file:///tuple-array-pattern-rename.rils".to_owned();
    let text = r#"
struct Item {
    hp: i32,
}

fn sum(pair: (Item, [Item; 1])) -> i32 {
    match pair {
        (Item { hp }, [Item { hp: other }]) => hp + other,
    }
}
"#;
    let (connection, _peer) = Connection::memory();
    let mut server = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server
        .open_document(uri.clone(), text.to_owned(), Some(1))
        .unwrap();

    let pos = position_of(text, "hp", 0);
    let edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": pos[0], "character": pos[1] },
            "newName": "health"
        }))
        .unwrap();
    let updated = apply_workspace_edit(&server, &edit);
    assert!(updated[&uri].contains("health: i32,"), "{}", updated[&uri]);
    assert!(
        updated[&uri].contains("(Item { health: hp }, [Item { health: other }]) => hp + other,"),
        "{}",
        updated[&uri]
    );
}

#[test]
fn rename_handles_or_patterns_guards_at_bindings_and_record_rest() {
    let uri = "file:///or-guard-at-rest-rename.rils".to_owned();
    let text = r#"
struct Item {
    hp: i32,
    mp: i32,
}

fn check(res: Result<Item, Item>) -> i32 {
    match res {
        Ok(item @ Item { hp, .. }) | Err(item @ Item { hp, .. }) if hp > 0 => item.hp + hp,
        _ => 0,
    }
}
"#;
    let (connection, _peer) = Connection::memory();
    let mut server = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server
        .open_document(uri.clone(), text.to_owned(), Some(1))
        .unwrap();

    // Rename `item` across both `Or` branches and the arm body.
    let item_pos = position_of(text, "item", 0);
    let item_edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": item_pos[0], "character": item_pos[1] },
            "newName": "entry"
        }))
        .unwrap();
    let item_updated = apply_workspace_edit(&server, &item_edit);
    assert!(
        item_updated[&uri].contains(
            "Ok(entry @ Item { hp, .. }) | Err(entry @ Item { hp, .. }) if hp > 0 => entry.hp + hp,"
        ),
        "{}",
        item_updated[&uri]
    );

    // Rename field `hp` -> expands shorthand inside `Or` + `..` record patterns!
    let hp_pos = position_of(text, "hp", 0);
    let hp_edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": hp_pos[0], "character": hp_pos[1] },
            "newName": "health"
        }))
        .unwrap();
    let hp_updated = apply_workspace_edit(&server, &hp_edit);
    assert!(
        hp_updated[&uri].contains("health: i32,"),
        "{}",
        hp_updated[&uri]
    );
    assert!(
        hp_updated[&uri].contains(
            "Ok(item @ Item { health: hp, .. }) | Err(item @ Item { health: hp, .. }) if hp > 0 => item.health + hp,"
        ),
        "{}",
        hp_updated[&uri]
    );
}

#[test]
fn rename_expands_shorthand_record_literals_for_field_and_local() {
    let text = "\
struct Point {
    x: i32,
    y: i32,
}

fn build() -> Point {
    let x = 10;
    let y = 20;
    Point { x, y }
}
";
    let uri = "file:///shorthand_record_literal.rils".to_owned();
    let (connection, _peer) = Connection::memory();
    let mut server = Server {
        connection,
        documents: Default::default(),
        workspace_documents: Default::default(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server
        .open_document(uri.clone(), text.to_owned(), Some(1))
        .unwrap();

    // 1. Rename struct field `x` -> `Point { px: x, y }`.
    let field_pos = position_of(text, "x", 0);
    let field_edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": field_pos[0], "character": field_pos[1] },
            "newName": "px"
        }))
        .unwrap();
    let field_updated = apply_workspace_edit(&server, &field_edit);
    assert!(
        field_updated[&uri].contains("px: i32,"),
        "{}",
        field_updated[&uri]
    );
    assert!(
        field_updated[&uri].contains("Point { px: x, y }"),
        "{}",
        field_updated[&uri]
    );

    // 2. Rename local variable `y` -> `Point { x, y: py }`.
    let local_pos = position_of(text, "y", 1);
    let local_edit = server
        .rename(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": local_pos[0], "character": local_pos[1] },
            "newName": "py"
        }))
        .unwrap();
    let local_updated = apply_workspace_edit(&server, &local_edit);
    assert!(
        local_updated[&uri].contains("let py = 20;"),
        "{}",
        local_updated[&uri]
    );
    assert!(
        local_updated[&uri].contains("Point { x, y: py }"),
        "{}",
        local_updated[&uri]
    );
}
