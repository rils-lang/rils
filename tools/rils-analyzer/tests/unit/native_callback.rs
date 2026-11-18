use super::{HashMap, HostContract, diagnostics, json, position, test_server};

#[test]
fn native_callback_contracts_are_visible_in_diagnostics_and_completion() {
    let text = include_str!("../fixtures/native_callback.rils");
    let uri = "file:///native-callback.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    let document = &server.documents[&uri];
    let errors = diagnostics(text, &document.analysis);
    assert!(
        errors.iter().any(|error| {
            error["message"].as_str().is_some_and(|message| {
                message.contains("capture capability") && message.contains("core::ops::FnMut")
            })
        }),
        "{errors:?}"
    );
    let offset = text.find("apply_twice").unwrap();
    let pos = position(text, offset);
    let items = server
        .completion(&json!({
            "textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}
        }))
        .unwrap();
    let item = items
        .as_array()
        .unwrap()
        .iter()
        .find(|item| super::completion_named(item, "apply_twice"))
        .unwrap();
    assert!(
        item["documentation"]
            .to_string()
            .contains("core::ops::FnMut"),
        "{item}"
    );
}
