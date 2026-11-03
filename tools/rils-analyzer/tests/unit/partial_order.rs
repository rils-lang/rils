use std::collections::HashMap;

#[test]
fn generic_supertraits_keep_rhs_in_completion_and_signature_help() {
    use super::{HostContract, completion_named, json, position, test_server};
    let text = include_str!("../fixtures/partial_order.rils");
    let result = rils_frontend::analysis::analyze(text).unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let uri = "file:///partial-order.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (call, rhs) in [
        ("left.partial_cmp(", "Right"),
        ("left.lt(", "U"),
        ("left.eq(", "U"),
        ("left.ge(", "i32"),
    ] {
        let start = text.find(call).unwrap();
        let pos = position(text, start + "left.".len());
        let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let method = &call["left.".len()..call.len() - 1];
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, method)),
            "missing {method} at {call}: {items}"
        );
        let pos = position(text, start + call.len());
        let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            label.contains(method) && label.contains(&format!("&{rhs}")),
            "{help}"
        );
    }
}
