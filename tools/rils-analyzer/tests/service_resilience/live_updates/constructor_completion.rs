use super::*;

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
