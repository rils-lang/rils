use super::{HashMap, HostContract, completion_named, json, position, test_server};

#[test]
fn standard_entries_complete_as_variants_macros_and_module_functions() {
    let text = include_str!("../fixtures/builtin_entries.rils");
    let uri = "file:///builtin-entries.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (path, name, kind) in [
        ("core::option::Some", "Some", 20),
        ("core::option::None", "None", 20),
        ("core::result::Ok", "Ok", 20),
        ("std::io::println", "println", 3),
    ] {
        let cursor = text.find(path).unwrap() + path.len() - name.len();
        let pos = position(text, cursor);
        let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let item = items
            .as_array()
            .unwrap()
            .iter()
            .find(|item| completion_named(item, name))
            .unwrap_or_else(|| panic!("{path}: {items}"));
        assert_eq!(item["kind"], kind, "{item}");
    }
    let items = server
        .completion(&json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}}))
        .unwrap();
    for name in ["Some", "None", "Ok", "Err", "assert!"] {
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, name)),
            "{name}: {items}"
        );
    }
    for name in [
        "type_of", "clone", "is_some", "is_none", "is_ok", "is_err", "println",
    ] {
        assert!(
            !items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| completion_named(item, name)),
            "{name}: {items}"
        );
    }
}

#[test]
fn aliases_share_constant_completion_hover_and_function_signatures() {
    let text = include_str!("../fixtures/associated_members.rils");
    let uri = "file:///associated-members.rils".to_owned();
    let analyzed = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (path, name, expected) in [
        ("Number::MAX", "MAX", "i16"),
        ("facade::Count::BITS", "BITS", "u32"),
        ("Real::EPSILON", "EPSILON", "f32"),
    ] {
        let start = text.find(path).unwrap();
        let cursor = start + path.len() - name.len();
        let pos = position(text, cursor);
        let params = json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}});
        let items = server.completion(&params).unwrap();
        let item = items
            .as_array()
            .unwrap()
            .iter()
            .find(|item| completion_named(item, name))
            .unwrap_or_else(|| panic!("{path}: {items}"));
        assert_eq!(item["kind"], 21);
        assert!(
            item["detail"].as_str().unwrap().contains(expected),
            "{item}"
        );
        let hover = server.hover(&params).unwrap().to_string();
        assert!(hover.contains(expected) && hover.contains(name), "{hover}");
    }
    let cursor = text.find("Number::add(").unwrap() + "Number::add(".len();
    let pos = position(text, cursor);
    let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    assert!(help.to_string().contains("i16"), "{help}");
}

#[test]
fn incomplete_alias_paths_recover_completion() {
    let text = include_str!("../fixtures/associated_members.rils");
    let end = text.find("Number::MAX").unwrap() + "Number::".len();
    let text = &text[..end];
    let uri = "file:///incomplete-associated-members.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    let pos = position(text, end);
    let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    assert!(
        items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "MAX")),
        "{items}"
    );
}

#[test]
fn source_types_do_not_receive_same_named_builtin_members() {
    let text = include_str!("../fixtures/associated_members.rils");
    let uri = "file:///shadow-associated-members.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    let cursor = text.find("Vec::marker").unwrap() + "Vec::".len();
    let pos = position(text, cursor);
    let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    assert!(
        !items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "new") || completion_named(item, "default")),
        "{items}"
    );
}
