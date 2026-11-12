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

#[test]
fn source_defaults_share_trait_identity_and_associated_signatures() {
    let text = include_str!("../fixtures/declared_default_members.rils");
    let uri = "file:///declared-default-members.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (receiver, expected_default) in [("native", true), ("declared", true), ("impostor", false)]
    {
        let offset = text.find(&format!("{receiver}.next(")).unwrap() + receiver.len() + 1;
        let pos = position(text, offset);
        let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let items = items.as_array().unwrap();
        let last = items.iter().find(|item| completion_named(item, "last"));
        assert_eq!(last.is_some(), expected_default, "{receiver}: {items:?}");
        if let Some(last) = last {
            assert!(
                last["label"]
                    .as_str()
                    .is_some_and(|label| label.contains("Option<string>")),
                "{receiver}: {last}"
            );
        }
        assert!(
            items.iter().any(|item| completion_named(item, "next")),
            "{receiver}: {items:?}"
        );
    }
}
