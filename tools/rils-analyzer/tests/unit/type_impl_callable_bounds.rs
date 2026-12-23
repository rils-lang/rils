use super::{HostContract, json, position, test_server};

#[test]
fn type_and_impl_callable_bounds_provide_member_completion_hover_and_diagnostics() {
    let text = include_str!("../fixtures/type_impl_callable_bounds.rils");
    let uri = "file:///type-impl-callable-bounds.rils".to_owned();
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

    let boxed_member = text.find("boxed.run_twice").unwrap() + "boxed.".len();
    let completion = server.completion(&at(boxed_member)).unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "run_twice"),
        "{completion}"
    );

    let plain_member = text.find("plain.func").unwrap() + "plain.".len();
    let plain_completion = server.completion(&at(plain_member)).unwrap();
    assert!(
        !plain_completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "run_twice"),
        "{plain_completion}"
    );

    let value_offset = text.find("let value").unwrap() + "let ".len();
    let hover = server.hover(&at(value_offset)).unwrap();
    assert!(hover.to_string().contains("i32"), "{hover}");
}
