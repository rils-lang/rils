use super::support::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn start() -> Client {
    Client::start(
        json!({"capabilities":{}, "workspaceFolders":[
            {"name":"one", "uri":uri(&fixture("reexports/one"))},
            {"name":"two", "uri":uri(&fixture("reexports/two"))}
        ]}),
        None,
    )
}

fn open(client: &mut Client, path: &Path, text: &str) {
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument":{
            "uri":uri(path), "text":text, "version":1, "languageId":"rils"
        }}),
    );
}

fn change(client: &mut Client, path: &Path, text: &str, version: u32) {
    client.notify(
        "textDocument/didChange",
        json!({"textDocument":{
        "uri":uri(path), "version":version
    }, "contentChanges":[{"text":text}]}),
    );
}

fn at(path: &Path, text: &str, needle: &str, advance: usize) -> Value {
    let offset = text.find(needle).unwrap() + advance;
    let before = &text[..offset];
    json!({"textDocument":{"uri":uri(path)}, "position":{
        "line":before.matches('\n').count(),
        "character":before.rsplit('\n').next().unwrap().encode_utf16().count()
    }})
}

fn definition(client: &mut Client, main: &Path, text: &str) -> Value {
    client.request(
        "textDocument/definition",
        at(main, text, "calculate(41)", 1),
    )["result"]
        .clone()
}

fn diagnostics(client: &Client, path: &Path) -> Value {
    client
        .notifications
        .iter()
        .rev()
        .find(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri(path)
        })
        .unwrap_or_else(|| panic!("no diagnostics for {}", path.display()))["params"]["diagnostics"]
        .clone()
}

fn decoded_tokens(response: &Value) -> Vec<(u64, u64, u64, u64)> {
    let mut tokens = Vec::new();
    let (mut line, mut column) = (0, 0);
    for token in response["result"]["data"]
        .as_array()
        .unwrap()
        .chunks_exact(5)
    {
        let delta = token[0].as_u64().unwrap();
        line += delta;
        column = if delta == 0 { column } else { 0 } + token[1].as_u64().unwrap();
        let length = token[2].as_u64().unwrap();
        tokens.push((line, column, length, token[3].as_u64().unwrap()));
    }
    tokens
}

#[path = "live_updates/body_edits.rs"]
mod body_edits;
#[path = "live_updates/constructor_completion.rs"]
mod constructor_completion;
#[path = "live_updates/inlay_types.rs"]
mod inlay_types;
#[path = "live_updates/member_details.rs"]
mod member_details;
#[path = "live_updates/unfinished_edits.rs"]
mod unfinished_edits;

#[test]
fn ranged_edits_reach_queries_and_idle_diagnostics_at_the_current_version() {
    let path = fixture("live_updates/call_edit.rils");
    let source = fs::read_to_string(&path).unwrap();
    let uri = uri(&path);
    let mut client = Client::start(json!({"capabilities": {}}), None);
    open(&mut client, &path, &source);
    let token = at(&path, &source, "17i32", 0)["position"].clone();
    let end = at(&path, &source, "17i32", 5)["position"].clone();
    let replace = |start: &Value, end: &Value, text: &str| json!({"range":{"start":start,"end":end},"text":text});
    let change = |client: &mut Client, version, edits: Value| {
        client.notify(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":version},"contentChanges":edits}),
        )
    };
    change(&mut client, 2, json!([replace(&token, &end, "true")]));
    let response = client.request("textDocument/hover", at(&path, &source, "let before", 4));
    assert!(
        response["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("before: bool"),
        "{response}"
    );
    let bool_end = at(&path, &source, "17i32", 4)["position"].clone();
    change(&mut client, 3, json!([replace(&token, &bool_end, "17i32")]));
    assert_eq!(client.wait_for_diagnostics(&uri, 3), json!([]));
    // Malformed transactions and duplicate versions cannot partially change the buffer.
    change(
        &mut client,
        4,
        json!([replace(&token, &end, "true"), {"range": {}, "text": "bad"}]),
    );
    change(&mut client, 3, json!([replace(&token, &end, "true")]));
    let response = client.request("textDocument/hover", at(&path, &source, "let before", 4));
    assert!(
        response["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("before: i32"),
        "{response}"
    );
    client.shutdown();
}

#[test]
fn selected_method_drives_signatures_and_definition_locations() {
    let project = fixture("trait_derive_symbols");
    let main = project.join("src/main.rils");
    let text = fs::read_to_string(&main).unwrap();
    let mut client = Client::start(json!({"capabilities": {}, "rootUri": uri(&project)}), None);
    open(&mut client, &main, &text);
    for (call, expected) in [
        (
            "Clone::clone(&item)",
            "fn clone(&Option<i32>) -> Option<i32>",
        ),
        (
            "<Option<i32> as Clone>::clone(&item)",
            "fn clone(&Option<i32>) -> Option<i32>",
        ),
        (
            "Duplicate::clone(&item)",
            "fn clone(&Option<i32>) -> Option<i32>",
        ),
        ("item.clone()", "fn clone() -> Option<i32>"),
        ("meter.inspect()", "fn inspect() -> bool"),
        ("meter.echo(true)", "fn echo(bool) -> bool"),
        ("value.echo(true)", "fn echo(bool) -> bool"),
    ] {
        let response = client.request(
            "textDocument/signatureHelp",
            at(&main, &text, call, call.find('(').unwrap() + 1),
        );
        assert_eq!(
            response["result"]["signatures"][0]["label"], expected,
            "{call}: {response}"
        );
    }
    let explicit = "Echo::echo(&meter, ";
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, &text, explicit, explicit.len()),
    );
    assert_eq!(help["result"]["activeParameter"], 1);
    assert_eq!(
        help["result"]["signatures"][0]["parameters"][1]["label"],
        "bool"
    );
    for (call, decl) in [
        ("envelope.inspect()", "fn inspect(&self) -> i32 { 1 }"),
        (
            "Inspect::inspect(&envelope)",
            "fn inspect(&self) -> i32 { 1 }",
        ),
        ("meter.inspect()", "fn inspect(&self) -> bool"),
        (
            "Inspect::inspect(&meter)",
            "fn inspect(&self) -> i32 { self.value }",
        ),
        (
            "meter.echo(true)",
            "fn echo<U>(&self, item: U) -> U { item }",
        ),
        ("value.echo(true)", "fn echo<U>(&self, item: U) -> U;"),
    ] {
        let method_start = call.rfind(['.', ':']).unwrap() + 1;
        let response = client.request(
            "textDocument/definition",
            at(&main, &text, call, method_start),
        );
        assert_eq!(response["result"]["uri"], uri(&main), "{call}: {response}");
        assert_eq!(
            response["result"]["range"]["start"],
            at(&main, &text, decl, 3)["position"],
            "{call}"
        );
    }
    let consumer = project.join("src/consumer.rils");
    let source = fs::read_to_string(&consumer).unwrap();
    open(&mut client, &consumer, &source);
    let response = client.request(
        "textDocument/definition",
        at(&consumer, &source, "value.read()", 7),
    );
    let target = project.join("src/readings.rils");
    let target_text = fs::read_to_string(&target).unwrap();
    assert_eq!(response["result"]["uri"], uri(&target));
    assert_eq!(
        response["result"]["range"]["start"],
        at(&target, &target_text, "fn read(&self) -> i32 { self", 3)["position"]
    );
    open(&mut client, &target, &target_text);
    let shifted = format!("\n{target_text}");
    change(&mut client, &target, &shifted, 2);
    let moved = client.request(
        "textDocument/definition",
        at(&consumer, &source, "value.read()", 7),
    );
    assert_eq!(moved["result"]["uri"], uri(&target));
    assert_eq!(
        moved["result"]["range"]["start"],
        at(&target, &shifted, "fn read(&self) -> i32 { self", 3)["position"]
    );
    let editing = text.replace("Clone::clone(&item);", "Clone::clone(;");
    change(&mut client, &main, &editing, 2);
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, &editing, "Clone::clone(;", "Clone::clone(".len()),
    );
    assert_eq!(
        help["result"]["signatures"][0]["label"], "fn clone(&Self) -> Self",
        "{help}"
    );
    let editing = text.replace("Echo::echo(&meter, true);", "Echo::echo(&meter, ;");
    change(&mut client, &main, &editing, 3);
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, &editing, explicit, explicit.len()),
    );
    assert_eq!(help["result"]["activeParameter"], 1, "{help}");
    assert_eq!(
        help["result"]["signatures"][0]["parameters"][1]["label"], "U",
        "{help}"
    );
    client.shutdown();
}

#[test]
fn trait_and_derive_symbols_match_the_source_in_loose_and_project_files() {
    let project = fixture("trait_derive_symbols");
    let entry = project.join("src/main.rils");
    let text = fs::read_to_string(&entry).unwrap();
    for (path, initialization, ticket_path) in [
        (
            fixture("loose_ticket.rils"),
            json!({"capabilities": {}}),
            "crate::Ticket",
        ),
        (
            entry.clone(),
            json!({"capabilities": {}}),
            "crate::main::Ticket",
        ),
        (
            entry,
            json!({"capabilities": {}, "rootUri": uri(&project)}),
            "crate::main::Ticket",
        ),
    ] {
        let mut client = Client::start(initialization, None);
        open(&mut client, &path, &text);
        let document = json!({"textDocument":{"uri":uri(&path)}});
        let response = client.request("textDocument/semanticTokens/full", document.clone());
        let tokens = decoded_tokens(&response);

        for (context, word, signature, kind) in [
            ("Iterator as Steps", "Iterator", "trait Iterator", 6),
            ("as Steps", "Steps", "trait Iterator", 6),
            ("I: Iterator", "Iterator", "trait Iterator", 6),
            ("C: IntoIterator", "IntoIterator", "trait IntoIterator", 6),
            ("I: Steps", "Steps", "trait Iterator", 6),
            ("I: core::iter::Iterator", "Iterator", "trait Iterator", 6),
            ("T: Sum<i32>", "Sum", "trait Add<Rhs = Self>", 6),
            ("impl Iterator", "Iterator", "trait Iterator", 6),
            ("for Ticket", "Ticket", "struct Ticket", 3),
            ("value: Iterator", "Iterator", "struct Iterator", 3),
            (
                "value: IntoIterator",
                "IntoIterator",
                "type IntoIterator",
                3,
            ),
        ] {
            let params = at(&path, &text, context, context.find(word).unwrap());
            let position = &params["position"];
            assert!(
                tokens.contains(&(
                    position["line"].as_u64().unwrap(),
                    position["character"].as_u64().unwrap(),
                    word.len() as u64,
                    kind
                )),
                "{context}: {tokens:?}"
            );
            let hover = client.request("textDocument/hover", params);
            let value = hover["result"]["contents"]["value"].as_str().unwrap();
            assert!(value.contains(signature), "{context}: {value}");
            if kind == 6 {
                let name = signature
                    .trim_start_matches("trait ")
                    .split('<')
                    .next()
                    .unwrap();
                match name {
                    "Iterator" => assert!(
                        value.contains("type Item;") && value.contains("fn next(&mut self)"),
                        "{value}"
                    ),
                    "IntoIterator" => assert!(
                        value.contains("type IntoIter;") && value.contains("fn into_iter(self)"),
                        "{value}"
                    ),
                    "Add" => assert!(
                        value.contains("type Output;") && value.contains("fn add(self, rhs: Rhs)"),
                        "{value}"
                    ),
                    _ => unreachable!(),
                }
                let documentation = rils_builtins::builtin(name).unwrap().documentation.trim();
                assert!(
                    value.ends_with(&format!("\n```\n\n{documentation}")),
                    "{value}"
                );
            }
        }
        let mut method = |context: &str, name: &str| {
            let params = at(&path, &text, context, context.rfind(name).unwrap() + 1);
            let hover = client.request("textDocument/hover", params);
            hover["result"]["contents"]["value"]
                .as_str()
                .unwrap_or_else(|| panic!("{context}: {hover}"))
                .to_owned()
        };
        let option = method("item.clone()", "clone");
        for context in [
            "Clone::clone(&item)",
            "<Option<i32> as Clone>::clone(&item)",
            "Duplicate::clone(&item)",
        ] {
            assert_eq!(method(context, "clone"), option, "{context}");
        }
        assert!(option.contains("core::option::Option") && option.contains("impl<T> Clone for Option<T>\nfn clone(&self) -> Self\nwhere\n    T: Clone,\n\nT = i32"), "{option}");
        let pair = method("pair.clone()", "clone");
        assert!(
            pair.contains("impl<T, E> Clone for Result<T, E>")
                && pair.contains("    T: Clone,\n    E: Clone,\n\nT = i32, E = bool"),
            "{pair}"
        );
        let derived = method("Clone::clone(&ticket)", "clone");
        assert_eq!(method("ticket.clone()", "clone"), derived);
        assert!(
            derived.contains(ticket_path)
                && derived.contains("impl Clone for Ticket\nfn clone(&self) -> Self"),
            "{derived}"
        );
        let source = method("envelope.inspect()", "inspect");
        assert_eq!(method("Inspect::inspect(&envelope)", "inspect"), source);
        assert!(source.contains("impl<T> Inspect for Envelope<T>\nfn inspect(&self) -> i32\nwhere\n    T: Clone,\n\nT = i32"), "{source}");
        let bound = method("value.clone()", "clone");
        assert!(
            bound.contains("core::clone::Clone")
                && bound.contains("fn clone(&self) -> Self\n\nSelf = T")
                && !bound.contains("impl "),
            "{bound}"
        );
        let inherent = method("meter.inspect()", "inspect");
        let generic = method("meter.echo(true)", "echo");
        let array = method("array.into_iter()", "into_iter");
        assert!(
            array.contains("impl<T, const N: usize> IntoIterator for [T; N]")
                && array.contains("T = i32, N = 2"),
            "{array}"
        );
        assert!(
            generic.contains("impl Echo for Meter\nfn echo<U>(&self, item: U) -> U")
                && generic.contains("U = bool"),
            "{generic}"
        );
        assert!(
            inherent.contains("bool") && !inherent.contains("impl Inspect"),
            "{inherent}"
        );
        let qualified = method("Inspect::inspect(&meter)", "inspect");
        assert!(
            qualified.contains("impl Inspect for Meter\nfn inspect(&self) -> i32"),
            "{qualified}"
        );
        for context in ["struct Ticket", "enum Mode"] {
            let params = at(&path, &text, context, 1);
            let declaration_line = params["position"]["line"].as_u64().unwrap();
            let name_start = context.find(' ').unwrap() as u64 + 1;
            assert!(
                tokens
                    .iter()
                    .all(|&(line, start, _, _)| line != declaration_line || start >= name_start)
            );
            let hover = client.request("textDocument/hover", params);
            assert!(hover["result"].is_null(), "{hover}");
        }
        // The generated Debug method borrows Ticket's name span. It must not
        // replace the type's identity in the definition or outline either.
        let target = client.request("textDocument/definition", at(&path, &text, "for Ticket", 4));
        assert_eq!(
            target["result"]["range"]["start"],
            at(&path, &text, "struct Ticket", 7)["position"]
        );
        let outline = client.request("textDocument/documentSymbol", document);
        let names: Vec<_> = outline["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["name"].as_str())
            .collect();
        assert!(names.contains(&"number") && names.contains(&"Idle") && names.contains(&"next"));
        assert!(
            !names.contains(&"fmt") && !names.contains(&"clone"),
            "{names:?}"
        );
        assert!(
            !diagnostics(&client, &path)
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == 1),
            "{:?}",
            diagnostics(&client, &path)
        );
        let editing = text.replace("Clone::clone(&item)", "Clone::clone");
        change(&mut client, &path, &editing, 2);
        let hover = client.request(
            "textDocument/hover",
            at(
                &path,
                &editing,
                "direct = Clone::clone",
                "direct = Clone::".len(),
            ),
        );
        let value = hover["result"]["contents"]["value"].as_str().unwrap();
        assert!(
            value.contains("fn clone(&self) -> Self") && !value.contains("impl "),
            "{value}"
        );
        client.shutdown();
    }
}

#[test]
fn live_updates_keep_cross_file_targets_signatures_references_and_diagnostics_current() {
    let mut client = start();
    let main = fixture("reexports/one/src/main.rils");
    let other = fixture("reexports/two/src/main.rils");
    let api = fixture("reexports/one/src/api.rils");
    let origin = fixture("reexports/one/src/origin.rils");
    let main_text = fs::read_to_string(&main).unwrap();
    let other_text = fs::read_to_string(&other).unwrap();
    let initial = definition(&mut client, &main, &main_text);
    assert_eq!(initial["uri"], uri(&origin));
    assert_eq!(initial["range"]["start"]["line"], 0);
    open(&mut client, &main, &main_text);
    assert_eq!(definition(&mut client, &main, &main_text), initial);
    let shifted = format!("\n{main_text}");
    change(&mut client, &main, &shifted, 2);
    assert_eq!(definition(&mut client, &main, &shifted), initial);
    open(&mut client, &api, &fs::read_to_string(&api).unwrap());
    change(
        &mut client,
        &api,
        include_str!("../fixtures/reexports/retarget.rils"),
        2,
    );
    let target = definition(&mut client, &main, &shifted);
    assert_eq!(target["uri"], uri(&origin));
    assert_eq!(target["range"]["start"]["line"], 1);
    assert!(diagnostics(&client, &main).as_array().unwrap().is_empty());
    let original = fs::read_to_string(&origin).unwrap();
    let references = client.request(
        "textDocument/references",
        at(&origin, &original, "replacement", 1),
    );
    let locations = references["result"].as_array().unwrap();
    assert!(
        locations
            .iter()
            .any(|location| location["uri"] == uri(&main)),
        "{references}"
    );
    assert!(
        locations
            .iter()
            .all(|location| !location["uri"].as_str().unwrap().contains("/two/")),
        "{references}"
    );
    open(&mut client, &origin, &original);
    change(
        &mut client,
        &origin,
        include_str!("../fixtures/live_updates/origin_bool.rils"),
        2,
    );
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, &shifted, "calculate(41)", 10),
    );
    assert!(
        help["result"]["signatures"][0]["label"]
            .as_str()
            .is_some_and(|value| value.contains("bool")),
        "{help}"
    );
    assert!(!diagnostics(&client, &main).as_array().unwrap().is_empty());
    let hover = client.request(
        "textDocument/hover",
        at(&main, &shifted, "calculate(41)", 1),
    );
    assert!(hover["result"].to_string().contains("bool"), "{hover}");
    let other_target = definition(&mut client, &other, &other_text);
    assert_eq!(
        other_target["uri"],
        uri(&fixture("reexports/two/src/origin.rils"))
    );
    assert_eq!(other_target["range"]["start"]["line"], 0);
    change(
        &mut client,
        &api,
        include_str!("../fixtures/live_updates/api_without_function.rils"),
        3,
    );
    let completion = include_str!("../fixtures/live_updates/api_completion.rils");
    let probe = fixture("reexports/one")
        .canonicalize()
        .unwrap()
        .join("src/probe.rils");
    open(&mut client, &probe, completion);
    let items = client.request(
        "textDocument/completion",
        at(&probe, completion, "crate::api::", 12),
    );
    let items = items["result"].as_array().unwrap();
    assert!(
        items.iter().any(|item| item["filterText"] == "Data"),
        "{items:?}"
    );
    assert!(
        items.iter().all(|item| item["filterText"] != "calculate"),
        "removed export survived: {items:?}"
    );
    client.shutdown();
}

#[test]
fn live_updates_recover_imported_signatures_and_fields_without_old_source_ranges() {
    let mut client = start();
    let main = fixture("reexports/one/src/main.rils");
    let origin = fixture("reexports/one/src/origin.rils");
    let main_text = fs::read_to_string(&main).unwrap();
    open(&mut client, &main, &main_text);
    let completion = include_str!("../fixtures/live_updates/completion.rils");
    change(&mut client, &main, completion, 2);
    let items = client.request("textDocument/completion", at(&main, completion, "data.", 5));
    assert!(
        items["result"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["filterText"] == "value")),
        "{items}"
    );
    let signature = include_str!("../fixtures/live_updates/signature.rils");
    change(&mut client, &main, signature, 3);
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, signature, "calculate(", 10),
    );
    assert!(
        help["result"]["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("i32")),
        "{help}"
    );
    let tokens = client.request(
        "textDocument/semanticTokens/full",
        json!({"textDocument":{"uri":uri(&main)}}),
    );
    assert!(
        decoded_tokens(&tokens).contains(&(1, 0, "calculate".len() as u64, 2)),
        "{tokens}"
    );
    let original = fs::read_to_string(&origin).unwrap();
    open(&mut client, &origin, &original);
    let new_type = original.replace(
        "compute(value: i32) -> i32 { value + 1 }",
        "compute(value: bool) -> bool { value }",
    );
    change(&mut client, &origin, &new_type, 2);
    let help = client.request(
        "textDocument/signatureHelp",
        at(&main, signature, "calculate(", 10),
    );
    assert_eq!(
        help["result"]["signatures"][0]["label"], "fn calculate(bool) -> bool",
        "{help}"
    );
    change(&mut client, &main, &main_text, 4);
    change(&mut client, &origin, &original, 3);
    change(
        &mut client,
        &origin,
        include_str!("../fixtures/live_updates/origin_invalid.rils"),
        4,
    );
    // Last-valid declarations keep dependent type checks useful; their old spans
    // cannot be presented as locations in the new, invalid revision.
    assert!(definition(&mut client, &main, &main_text).is_null());
    assert!(diagnostics(&client, &main).as_array().unwrap().is_empty());
    assert!(!diagnostics(&client, &origin).as_array().unwrap().is_empty());
    let restored = format!("\n{}", fs::read_to_string(&origin).unwrap());
    change(&mut client, &origin, &restored, 5);
    let target = definition(&mut client, &main, &main_text);
    assert_eq!(target["uri"], uri(&origin));
    assert_eq!(target["range"]["start"]["line"], 1);
    client.shutdown();
}

#[test]
fn live_updates_closing_a_project_document_restores_disk_declarations() {
    let mut client = start();
    let main = fixture("reexports/one/src/main.rils");
    let api = fixture("reexports/one/src/api.rils");
    let text = fs::read_to_string(&main).unwrap();
    open(&mut client, &api, &fs::read_to_string(&api).unwrap());
    change(
        &mut client,
        &api,
        include_str!("../fixtures/reexports/retarget.rils"),
        2,
    );
    assert_eq!(
        definition(&mut client, &main, &text)["range"]["start"]["line"],
        1
    );
    client.notify(
        "textDocument/didClose",
        json!({"textDocument":{"uri":uri(&api)}}),
    );
    let restored = definition(&mut client, &main, &text);
    assert_eq!(
        restored["uri"],
        uri(&fixture("reexports/one/src/origin.rils"))
    );
    assert_eq!(restored["range"]["start"]["line"], 0);
    assert_eq!(diagnostics(&client, &api), json!([]));
    client.shutdown();
}

#[test]
fn live_updates_reopen_loose_documents_without_reusing_a_different_source_identity() {
    let mut client = start();
    client.open_healthy();
    client.assert_healthy();
    client.notify(
        "textDocument/didClose",
        json!({"textDocument":{"uri":"file:///resilience/healthy.rils"}}),
    );
    client.open_healthy();
    client.assert_healthy();
    assert!(
        !client
            .notifications
            .iter()
            .any(|notification| notification["method"] == "window/showMessage")
    );
    client.shutdown();
}

#[test]
fn turning_a_library_into_a_script_invalidates_its_imports() {
    let mut client = start();
    let origin = fixture("reexports/one/src/origin.rils");
    let api = fixture("reexports/one/src/api.rils");
    let original = fs::read_to_string(&origin).unwrap();
    open(&mut client, &api, &fs::read_to_string(&api).unwrap());
    open(&mut client, &origin, &original);
    change(
        &mut client,
        &origin,
        &format!("{original}\nlet local = 1;"),
        2,
    );
    client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":uri(&api)}}),
    );
    assert!(
        diagnostics(&client, &api)
            .to_string()
            .contains("cannot import script"),
        "{}",
        diagnostics(&client, &api)
    );
    change(&mut client, &origin, &original, 3);
    client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":uri(&api)}}),
    );
    assert_eq!(diagnostics(&client, &api), json!([]));
    client.shutdown();
}
