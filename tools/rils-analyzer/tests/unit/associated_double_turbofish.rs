use super::{HostContract, json, position, test_server};

#[test]
fn dual_owner_and_method_turbofish_supports_hover_and_goto_definition() {
    let text = include_str!("../fixtures/associated_double_turbofish.rils");
    let uri = "file:///associated-double-turbofish.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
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

    let call_method = text.find("make::<bool>").unwrap() + 1;
    let definition = server.definition(&at(call_method), false).unwrap();
    let expected_line = position(text, text.find("fn make").unwrap())[0];
    assert_eq!(
        definition["range"]["start"]["line"].as_u64(),
        Some(expected_line as u64),
        "{definition}"
    );

    let hover = server.hover(&at(call_method)).unwrap();
    assert!(hover.to_string().contains("make"), "{hover}");

    let factory_offset = text.find("let factory").unwrap() + "let ".len();
    let factory_hover = server.hover(&at(factory_offset)).unwrap();
    assert!(
        factory_hover.to_string().contains("(i32, char)"),
        "{factory_hover}"
    );
}
