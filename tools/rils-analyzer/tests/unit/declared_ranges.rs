use super::{HostContract, completion_named, json, position, test_server};
use std::collections::HashMap;

#[test]
fn finite_native_instances_expose_inferred_members_and_signatures() {
    let text = include_str!("../fixtures/declared_ranges.rils");
    let analysis = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let uri = "file:///declared-ranges.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    let start = text.find("range.current(").unwrap();
    let pos = position(text, start + "range.".len());
    let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    for method in ["current", "next", "clone"] {
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, method)),
            "{items}"
        );
    }
    let pos = position(text, start + "range.current(".len());
    let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|s| s.contains("i16")),
        "{help}"
    );
}
