use super::{HashMap, HostContract, json, position, test_server};

#[test]
fn generic_type_defaults_share_hover_completion_and_signatures() {
    let text = include_str!("../fixtures/generic_type_defaults.rils");
    let uri = "file:///generic-type-defaults.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let at = |offset| {
        let [line, character] = position(text, offset);
        json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
    };
    let field = text.find("slot.value").unwrap() + "slot.".len();
    let declaration = server.hover(&at(text.find("Slot<T").unwrap())).unwrap();
    assert!(declaration.to_string().contains("T = i32"), "{declaration}");
    let completion = server.completion(&at(field)).unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "value"
                && item["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("i32"))),
        "{completion}"
    );
    let alias = text.find(": Stored").unwrap() + 2;
    let hover = server.hover(&at(alias)).unwrap();
    assert!(
        hover.to_string().contains("Slot&lt;i32&gt;") || hover.to_string().contains("Slot<i32>"),
        "{hover}"
    );
    let call = text.rfind("read(").unwrap() + "read(".len();
    let signature = server.signature_help(&at(call)).unwrap();
    assert!(signature.to_string().contains("Slot<i32>"), "{signature}");
}
