use super::*;

#[test]
fn field_hover_and_incomplete_completions_follow_the_accessing_module() {
    let path = fixture("live_updates/field_visibility.rils");
    let template = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(json!({"capabilities": {}}), None);
    open(&mut client, &path, &template);
    let hover = client.request("textDocument/hover", at(&path, &template, "fn scoped()", 4));
    assert!(
        hover["result"]
            .to_string()
            .contains("pub(in crate::model) fn scoped"),
        "{hover}"
    );
    for (field, expected) in [
        ("packet.hidden", "hidden: i32"),
        ("packet.timestamp", "pub(crate) timestamp: i32"),
        ("packet.value", "pub value: i32"),
        ("error.message", "pub message: string"),
    ] {
        let hover = client.request(
            "textDocument/hover",
            at(&path, &template, field, field.find('.').unwrap() + 2),
        );
        assert!(hover["result"].to_string().contains(expected), "{hover}");
    }
    let pattern = client.request(
        "textDocument/hover",
        at(&path, &template, "timestamp: stamp", 1),
    );
    assert!(
        pattern["result"]
            .to_string()
            .contains("pub(crate) timestamp: i32"),
        "{pattern}"
    );
    for (i, (original, edit, inside)) in [
        ("packet.hidden", "packet.", true),
        ("packet.timestamp + packet.value", "packet.", false),
        ("packet.timestamp + packet.value", "Reading { ", false),
    ]
    .into_iter()
    .enumerate()
    {
        let cursor = template.find(original).unwrap() + edit.len();
        let text = template.replace(original, edit);
        change(&mut client, &path, &text, i as u32 + 2);
        let response = client.request(
            "textDocument/completion",
            at(&path, &text, &text[..cursor], cursor),
        );
        let items = response["result"].as_array().unwrap();
        for (name, expected) in [
            ("timestamp", "pub(crate) timestamp: i32"),
            ("value", "pub value: i32"),
        ] {
            assert!(
                items
                    .iter()
                    .any(|item| item["label"] == name && item["detail"] == expected),
                "{edit}: {items:?}"
            );
        }
        assert_eq!(
            items.iter().any(|item| item["label"] == "hidden"),
            inside,
            "{items:?}"
        );
    }
    let cursor = template.find("error.message").unwrap() + "error.".len();
    let text = template.replace("error.message", "error.");
    change(&mut client, &path, &text, 10);
    let response = client.request(
        "textDocument/completion",
        at(&path, &text, &text[..cursor], cursor),
    );
    assert!(
        response["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "message" && item["detail"] == "pub message: string"),
        "{response}"
    );
    for (original, edit, inside) in [
        ("helpers::internal()", "helpers::", true),
        ("packet.timestamp + packet.value", "model::helpers::", false),
    ] {
        let cursor = template.find(original).unwrap() + edit.len();
        let text = template.replace(original, edit);
        change(&mut client, &path, &text, if inside { 11 } else { 12 });
        let response = client.request(
            "textDocument/completion",
            at(&path, &text, &text[..cursor], cursor),
        );
        let items = response["result"].as_array().unwrap();
        for name in ["internal", "scoped"] {
            assert_eq!(
                items.iter().any(|item| item["label"] == name),
                inside,
                "{response}"
            );
        }
        assert!(
            !items.iter().any(|item| item["label"] == "secret"),
            "{response}"
        );
    }
    client.shutdown();
}

#[test]
fn completions_follow_the_constructor_and_trait_declarations_at_the_cursor() {
    let path = fixture("live_updates/constructor_edit.rils");
    let template = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(json!({"capabilities": {}}), None);
    open(&mut client, &path, &template);
    for (index, (edit, kind, expected)) in [
        ("Clone::|", 2, "clone"),
        ("Duplicate::cl|", 2, "clone"),
        ("Iterator::It|", 7, "Item"),
        ("Label::|", 2, "label"),
        ("model::Label::|", 7, "Item"),
        ("Direction::|", 20, "North South"),
        ("Reading::|", 20, "Missing Named Value"),
        ("Sample::Va|", 20, "Value"),
        ("Option::So|", 20, "Some"),
        ("Pair { |", 5, "first second"),
        ("Pair {|}", 5, "first second"),
        ("model::Pair { sec| }", 5, "second"),
        ("Numbers { first: 1, | }", 5, "second"),
        ("Half { | }", 5, "first second"),
        ("Later { |", 5, "tail"),
        ("Point { x: (1, 2), |", 5, "y"),
        ("Reading::Named { | }", 5, "value"),
        ("Pair { second: Point { x: 1, | }, first: 0 }", 5, "y"),
        ("Pair { first: Point { x: 1, y: 2 }, | }", 5, "second"),
        ("Pair { fi|, second: 0 }", 5, "first"),
        ("Point { x: 1, y: 2, | }", 5, ""),
        ("Pair { first: local_| }", 6, "local_value"),
        ("Point { x: 1, // next field\n    | }", 5, "y"),
        ("Pa|\n    let broken = (", 7, "Pair"),
    ]
    .into_iter()
    .enumerate()
    {
        let text = template.replace(
            "let edit = 0;",
            &format!("let edit = {}", edit.replace('|', "")),
        );
        change(&mut client, &path, &text, index as u32 + 2);
        let needle = "let edit = ";
        let mut query = at(&path, &text, needle, needle.len() + edit.find('|').unwrap());
        if edit == "Pair {|}" {
            query["context"] = json!({"triggerKind":2,"triggerCharacter":"{"});
        }
        let reply = client.request("textDocument/completion", query);
        let items = reply["result"].as_array().unwrap();
        let mut names = items
            .iter()
            .filter(|item| item["kind"] == kind)
            .map(|item| {
                item["filterText"]
                    .as_str()
                    .or(item["label"].as_str())
                    .unwrap()
            })
            .collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(
            names,
            expected.split_whitespace().collect::<Vec<_>>(),
            "{edit}: {items:?}"
        );
        if kind == 5 {
            assert_eq!(items.len(), names.len(), "{edit} returned non-fields");
        }
    }
    let text = template.replace("let edit = 0;", "let edit = Pair { first:  }");
    change(&mut client, &path, &text, 100);
    let query = at(&path, &text, "first:  }", "first: ".len());
    let reply = client.request("textDocument/completion", query);
    assert!(
        reply["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "local_value")
    );
    let text = template.replace("let edit = 0;", "let edit = ");
    change(&mut client, &path, &text, 101);
    let mut query = at(&path, &text, "let edit = ", "let edit = ".len());
    query["context"] = json!({"triggerKind":2,"triggerCharacter":" "});
    let reply = client.request("textDocument/completion", query);
    assert_eq!(reply["result"]["isIncomplete"], true);
    assert!(
        reply["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "Pair")
    );
    client.shutdown();
}

#[test]
fn constructor_completion_respects_project_reexports_and_unsaved_declarations() {
    let root = fixture("reexport_boundaries");
    let path = root.join("src/main.rils");
    let origin = root.join("src/origin.rils");
    let template = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(json!({"rootUri":uri(&root), "capabilities":{}}), None);
    open(&mut client, &path, &template);
    let origin_text = fs::read_to_string(&origin).unwrap();
    open(
        &mut client,
        &origin,
        &origin_text.replace("Record { value: i32 }", "Record { timestamp: i32 }"),
    );
    for (index, (edit, expected)) in [
        ("Event::", "Empty Item Record"),
        ("Record { ", "timestamp"),
        ("crate::api::Message::Named { ", "value"),
    ]
    .into_iter()
    .enumerate()
    {
        let text = template.replace(
            "score(Empty) +",
            &format!("let edit = {edit}\n    score(Empty) +"),
        );
        change(&mut client, &path, &text, index as u32 + 2);
        let needle = format!("let edit = {edit}");
        let reply = client.request(
            "textDocument/completion",
            at(&path, &text, &needle, needle.len()),
        );
        let mut names = reply["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<Vec<_>>();
        names.sort_unstable();
        assert_eq!(
            names,
            expected.split_whitespace().collect::<Vec<_>>(),
            "{edit}"
        );
    }
    client.shutdown();
}
