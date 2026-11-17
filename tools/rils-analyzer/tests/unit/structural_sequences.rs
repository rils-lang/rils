use super::{HostContract, completion_named, json, position, test_server};
use std::collections::HashMap;

#[test]
fn structural_sequence_completion_uses_declared_receivers() {
    let text = include_str!("../fixtures/structural_sequences.rils");
    let analysis = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let uri = "file:///structural-sequences.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (receiver, owned) in [("values", false), ("array", true), ("borrowed", false)] {
        let offset = text.find(&format!("{receiver}.len(")).unwrap() + receiver.len() + 1;
        let pos = position(text, offset);
        let result = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let items = result.as_array().unwrap();
        for name in ["len", "iter", "contains", "is_empty"] {
            assert!(
                items.iter().any(|item| completion_named(item, name)),
                "{receiver}: {result}"
            );
        }
        for name in ["push", "clear", "truncate"] {
            assert!(
                !items.iter().any(|item| completion_named(item, name)),
                "{receiver}: {result}"
            );
        }
        assert_eq!(
            items.iter().any(|item| completion_named(item, "into_iter")),
            owned,
            "{receiver}: {result}"
        );
    }
}
