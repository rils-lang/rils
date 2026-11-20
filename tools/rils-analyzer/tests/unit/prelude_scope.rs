use super::{HostContract, json, position, test_server};

#[test]
fn native_type_reexports_preserve_native_completion_and_source_navigation() {
    let text = include_str!("../fixtures/native_type_reexports.rils");
    let uri = "file:///native-type-reexports.rils".to_owned();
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
    let completion = server
        .completion(&at(text.find("native.push").unwrap() + "native.".len()))
        .unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "push"),
        "{completion}"
    );
    let declaration = text.find("struct Vec").unwrap() + "struct ".len();
    let definition = server
        .definition(&at(text.find("own: Vec").unwrap() + "own: ".len()))
        .unwrap();
    let [line, character] = position(text, declaration);
    assert_eq!(definition["uri"], uri);
    assert_eq!(
        definition["range"]["start"],
        json!({"line":line, "character":character})
    );
    let hover = server
        .hover(&at(text.find("native.push").unwrap() + "native.".len()))
        .unwrap();
    assert!(hover.to_string().contains("i32"), "{hover}");
}

#[test]
fn prelude_scope_preserves_user_navigation_and_native_completion() {
    let text = include_str!("../fixtures/prelude_scope.rils");
    let uri = "file:///prelude-scope.rils".to_owned();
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
    let usage = text.find("value: Vec").unwrap() + "value: ".len();
    let definition = server.definition(&at(usage)).unwrap();
    let [line, character] = position(text, text.find("struct Vec").unwrap() + "struct ".len());
    assert_eq!(definition["uri"], uri);
    assert_eq!(
        definition["range"]["start"],
        json!({"line": line, "character": character})
    );
    let field = text.find("own.value").unwrap() + "own.".len();
    let completion = server.completion(&at(field)).unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "value"),
        "{completion}"
    );
    assert!(
        !completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "push"),
        "{completion}"
    );
    let native = text.find("native.push").unwrap() + "native.".len();
    let completion = server.completion(&at(native)).unwrap();
    assert!(
        completion
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterText"] == "push"),
        "{completion}"
    );
    let hover = server.hover(&at(field)).unwrap();
    assert!(hover.to_string().contains("i32"), "{hover}");
}
