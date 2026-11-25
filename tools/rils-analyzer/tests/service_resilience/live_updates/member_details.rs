use super::*;

#[test]
fn hover_and_completion_keep_receivers_and_instantiated_fields() {
    let path = fixture("live_updates/member_details.rils");
    let text = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(json!({"capabilities": {}}), None);
    open(&mut client, &path, &text);
    for (needle, expected) in [
        (
            "Some(42).unwrap",
            "impl<T> Option<T>\nfn unwrap(self) -> T\n\nT = i32",
        ),
        (
            "Some(number).unwrap_or",
            "fn unwrap_or(self, default: T) -> T",
        ),
        (
            "result.unwrap",
            "impl<T, E> Result<T, E>\nfn unwrap(self) -> T\n\nT = i32, E = string",
        ),
        ("text.bytes", "fn bytes(&self) -> Iter<u8>"),
        ("Some(number).map", "U = string"),
        ("handler.entry", "entry: fn(i32) -> i32"),
        (
            "values.push",
            "impl<T> Vec<T>\nfn push(&mut self, value: T)",
        ),
        ("bytes.collect_vec", "impl<T> Iterator for Iter<T>"),
        (
            "bytes.collect_vec",
            "Vec<<Self as Iterator>::Item> = Vec<u8>",
        ),
        (
            "Record { entry: 7 }.take",
            "impl<T> Record<T>\nfn take(self) -> T\n\nT = i32",
        ),
        (
            "value.checked_add",
            "fn checked_add(self, other: i32) -> Option<i32>",
        ),
        ("Some(value).clone", "impl<T> Clone for Option<T>"),
        ("record.entry", "entry: i32"),
        ("pair.1", "pub 1: string"),
    ] {
        let advance = needle.find('.').unwrap() + 1;
        let reply = client.request("textDocument/hover", at(&path, &text, needle, advance));
        let hover = reply["result"]["contents"]["value"]
            .as_str()
            .unwrap_or_default();
        assert!(hover.contains(expected), "{needle}: {hover}");
        if matches!(
            needle,
            "text.bytes" | "value.checked_add" | "record.entry" | "pair.1"
        ) {
            assert!(
                !hover.contains("impl ") && !hover.contains("field "),
                "{needle}: {hover}"
            );
        }
    }
    assert_eq!(diagnostics(&client, &path), json!([]));
    let reply = client.request(
        "textDocument/signatureHelp",
        at(&path, &text, "values.push(", 12),
    );
    assert_eq!(
        reply["result"]["signatures"][0]["parameters"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for (needle, expected) in [
        ("text.bytes", "fn bytes(&self)"),
        ("values.push", "fn push(&mut self, value: i32)"),
    ] {
        let reply = client.request(
            "textDocument/completion",
            at(&path, &text, needle, needle.find('.').unwrap() + 1),
        );
        assert!(
            reply["result"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["detail"]
                    .as_str()
                    .is_some_and(|s| s.contains(expected))),
            "{needle}: {reply}"
        );
    }
    for (index, suffix) in ["", "1", "9"].iter().enumerate() {
        let edited = text.replace("pair.1;", &format!("pair.{suffix};"));
        change(&mut client, &path, &edited, index as u32 + 2);
        let reply = client.request(
            "textDocument/completion",
            at(&path, &edited, "pair.", 5 + suffix.len()),
        );
        let items = reply["result"].as_array().unwrap();
        let fields: Vec<_> = items.iter().filter(|item| item["kind"] == 5).collect();
        let expected: Vec<_> = [("0", "bool"), ("1", "string"), ("2", "i32")]
            .into_iter()
            .filter(|(name, _)| name.starts_with(suffix))
            .collect();
        assert_eq!(fields.len(), expected.len(), "pair.{suffix}: {items:?}");
        for (item, (name, ty)) in fields.iter().zip(expected) {
            assert_eq!(item["label"], name);
            assert_eq!(item["insertText"], name);
            assert_eq!(item["detail"], format!("pub {name}: {ty}"));
        }
        if *suffix == "9" {
            assert!(items.is_empty());
        }
    }
    client.shutdown();
}

#[test]
fn unresolved_method_calls_report_the_member_and_receiver() {
    let path = fixture("live_updates/unresolved_members.rils");
    let text = fs::read_to_string(&path).unwrap();
    let mut client = Client::start(json!({"capabilities": {}}), None);
    open(&mut client, &path, &text);
    for (name, receiver) in [
        ("unknown_number", "`i32`"),
        ("unknown_generic", "`T`"),
        ("missing_qualified", "trait `Clone`"),
    ] {
        let reply = client.request("textDocument/hover", at(&path, &text, name, 1));
        let message = format!("cannot resolve member `{name}` on {receiver}");
        assert_eq!(reply["result"]["contents"]["value"], message, "{reply}");
        assert!(
            diagnostics(&client, &path)
                .as_array()
                .unwrap()
                .iter()
                .any(|d| {
                    d["message"] == message
                        && d["severity"] == 1
                        && d["range"] == reply["result"]["range"]
                })
        );
    }
    let signature = client.request(
        "textDocument/signatureHelp",
        at(&path, &text, "absent_inner(1", "absent_inner(".len()),
    );
    assert!(signature["result"].is_null(), "{signature}");
    let completion = client.request(
        "textDocument/completion",
        at(&path, &text, "outside.bytes", "outside.".len()),
    );
    assert_eq!(completion["result"], json!([]), "{completion}");
    let completion = client.request("textDocument/completion", at(&path, &text, "w.only_int", 2));
    let items = completion["result"].as_array().unwrap();
    assert!(items.iter().any(|item| item["filterText"] == "item"));
    assert!(!items.iter().any(|item| item["filterText"] == "only_int"));
    for (receiver, allowed) in [("yes", true), ("no", false)] {
        let needle = format!("{receiver}.copy_only");
        let site = at(&path, &text, &needle, receiver.len() + 1);
        let completion = client.request("textDocument/completion", site.clone());
        let items = completion["result"].as_array().unwrap();
        assert_eq!(
            items.iter().any(|item| item["filterText"] == "copy_only"),
            allowed,
            "{completion}"
        );
        assert!(!items.iter().any(|item| item["filterText"] == "only_int"));
        let hover = client.request("textDocument/hover", site);
        let detail = hover["result"]["contents"]["value"].as_str().unwrap();
        let expected = if allowed {
            "where\n    T: Copy,\n\nT = U"
        } else {
            "`U` does not implement required trait `Copy`"
        };
        assert!(detail.contains(expected), "{receiver}: {detail}");
    }
    client.shutdown();
}
