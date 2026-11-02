use super::{HashMap, HostContract, completion_named, json, test_server};

#[test]
fn numeric_arithmetic_methods_are_visible_with_concrete_signatures() {
    let text = include_str!("../fixtures/arithmetic_traits.rils");
    let analyzed = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let uri = "file:///arithmetic-traits.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (line, name) in [(1, "add"), (2, "sub"), (3, "mul"), (4, "div"), (5, "rem")] {
        let items = server
            .completion(&json!({
                "textDocument": { "uri": uri }, "position": { "line": line, "character": 6 }
            }))
            .unwrap();
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, name)),
            "{items}"
        );
        let help = server
            .signature_help(&json!({
                "textDocument": { "uri": uri }, "position": { "line": line, "character": 10 }
            }))
            .unwrap();
        let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            signature.contains(name) && signature.contains("i32"),
            "{help}"
        );
    }
}
