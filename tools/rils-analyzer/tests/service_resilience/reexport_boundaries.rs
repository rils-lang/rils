use super::support::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reexport_boundaries")
}

fn uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn at(path: &Path, source: &str, needle: &str, advance: usize) -> Value {
    let before = &source[..source.find(needle).unwrap() + advance];
    json!({"textDocument":{"uri":uri(path)}, "position":{
        "line":before.matches('\n').count(),
        "character":before.rsplit('\n').next().unwrap().encode_utf16().count()
    }})
}

#[test]
fn reexport_boundaries_keep_variant_navigation_and_public_completion_consistent() {
    let root = fixture();
    let mut client = Client::start(json!({"capabilities":{}, "rootUri":uri(&root)}), None);
    let main = root.join("src/main.rils");
    let origin = root.join("src/origin.rils");
    let text = fs::read_to_string(&main).unwrap();
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument":{
            "uri":uri(&main), "text":text, "languageId":"rils", "version":1
        }}),
    );
    for (needle, line) in [
        ("Empty =>", 1),
        ("Value(value)", 2),
        ("Record { value }", 3),
        ("Value(20)", 2),
        ("calculate(21)", 5),
    ] {
        let location = client.request("textDocument/definition", at(&main, &text, needle, 1));
        assert_eq!(
            location["result"]["uri"],
            uri(&origin),
            "{needle}: {location}"
        );
        assert_eq!(
            location["result"]["range"]["start"]["line"], line,
            "{needle}: {location}"
        );
    }
    let original = fs::read_to_string(&origin).unwrap();
    for needle in ["text.len()", "value.len()"] {
        let hover = client.request("textDocument/hover", at(&main, &text, needle, 1));
        assert!(
            hover["result"].to_string().contains("string"),
            "{needle}: {hover}"
        );
    }
    let references = client.request(
        "textDocument/references",
        at(&origin, &original, "Item(i32)", 1),
    );
    let lines = references["result"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|location| location["uri"] == uri(&main))
        .filter_map(|location| location["range"]["start"]["line"].as_u64())
        .collect::<Vec<_>>();
    assert!(lines.contains(&4) && lines.contains(&9), "{references}");
    let probe = root.join("src/probe.rils");
    let source = include_str!("../fixtures/reexport_boundaries/completion.rils");
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument":{
            "uri":uri(&probe), "text":source, "languageId":"rils", "version":1
        }}),
    );
    let completion = client.request(
        "textDocument/completion",
        at(&probe, source, "crate::api::", 12),
    );
    let items = completion["result"].as_array().unwrap();
    for expected in ["Event", "Empty", "Value", "Record", "calculate"] {
        assert!(
            items.iter().any(|item| item["filterText"] == expected),
            "{expected}: {completion}"
        );
    }
    for private in ["local", "LocalEvent"] {
        assert!(
            items.iter().all(|item| item["filterText"] != private),
            "{completion}"
        );
    }
    client.shutdown();
}
