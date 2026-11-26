use super::*;

#[test]
fn unfinished_call_keeps_current_signature_hovers_and_tokens() {
    let path = fixture("live_updates/call_edit.rils");
    let complete = fs::read_to_string(&path).unwrap();
    for project in [false, true] {
        let root = fixture("trait_derive_symbols");
        let path = if project {
            root.join("src/main.rils")
        } else {
            path.clone()
        };
        let mut client = Client::start(
            if project {
                json!({"capabilities": {}, "rootUri": uri(&root)})
            } else {
                json!({"capabilities": {}})
            },
            None,
        );
        for (index, (line, label)) in [
            ("Clone::clone(", "fn clone(&Self) -> Self"),
            ("Clone::clone( // 🪻", "fn clone(&Self) -> Self"),
            ("Clone::clone()", "fn clone(&Self) -> Self"),
            ("Clone::clone(;", "fn clone(&Self) -> Self"),
            ("Clone::clone(&before", "fn clone(&i32) -> i32"),
            ("Clone::clone(\n        &before", "fn clone(&i32) -> i32"),
            ("Clone::clone(&before);", "fn clone(&i32) -> i32"),
        ]
        .into_iter()
        .enumerate()
        {
            let text = complete.replace("Clone::clone(&before);", line);
            if index == 0 {
                open(&mut client, &path, &text);
            } else {
                change(&mut client, &path, &text, index as u32 + 1);
            }
            let help = client.request(
                "textDocument/signatureHelp",
                at(&path, &text, "Clone::clone(", "Clone::clone(".len()),
            );
            assert_eq!(
                help["result"]["signatures"][0]["label"], label,
                "{line}: {help}"
            );
            let outside = client.request(
                "textDocument/signatureHelp",
                at(&path, &text, "keep(before);", 2),
            );
            assert!(outside["result"].is_null(), "{line}: {outside}");
            let call = client.request("textDocument/hover", at(&path, &text, "Clone::clone(", 9));
            assert!(
                call["result"]["contents"]["value"]
                    .as_str()
                    .is_some_and(|s| s.contains("fn clone(&self) -> Self")),
                "{line}: {call}"
            );
            let response = client.request(
                "textDocument/semanticTokens/full",
                json!({"textDocument": {"uri": uri(&path)}}),
            );
            let tokens = decoded_tokens(&response);
            for (needle, advance, name) in [("let before", 4, "before"), ("let after", 4, "after")]
            {
                let query = at(&path, &text, needle, advance);
                assert!(
                    tokens.contains(&(
                        query["position"]["line"].as_u64().unwrap(),
                        query["position"]["character"].as_u64().unwrap(),
                        name.len() as u64,
                        0
                    )),
                    "{line}: missing token for {name}"
                );
                let hover = client.request("textDocument/hover", query.clone());
                assert_eq!(
                    hover["result"]["range"]["start"], query["position"],
                    "{line}: {hover}"
                );
                assert!(
                    hover["result"]["contents"]["value"]
                        .as_str()
                        .is_some_and(|s| s.contains(&format!("{name}: i32"))),
                    "{line}: {hover}"
                );
            }
            let errors = diagnostics(&client, &path);
            assert_eq!(
                errors
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["message"].as_str().unwrap().contains("parse error")),
                text != complete,
                "{line}: {errors}"
            );
        }
        client.shutdown();
    }
}

#[test]
fn editor_queries_across_semicolonless_statements() {
    let path = fixture("live_updates/semicolon_edit.rils");
    let complete = fs::read_to_string(&path).unwrap();
    // Omit statement terminators throughout the file, keeping the array repeat separator.
    let source = complete
        .lines()
        .map(|line| line.trim_end_matches(';'))
        .collect::<Vec<_>>()
        .join("\n");
    let mut client = Client::start(json!({"capabilities": {}}), None);
    for (index, (edit, method, expected)) in [
        ("item.", "completion", "score"),
        ("Number::", "completion", "MAX"),
        ("su", "completion", "sum"),
        ("add(sum,", "signatureHelp", "fn add(i32, i32) -> i32"),
        ("add(sum, &", "signatureHelp", "fn add(i32, i32) -> i32"),
        ("sum.clone(", "signatureHelp", "fn clone() -> i32"),
        (
            "Duplicate::clone(",
            "signatureHelp",
            "fn clone(&Self) -> Self",
        ),
        ("assert!(", "hover", "macro assert!"),
        ("let pending =", "hover", "sum: i32"),
        ("let first = sum let next = first", "hover", "sum: i32"),
        ("sum +", "hover", "sum: i32"),
    ]
    .into_iter()
    .enumerate()
    {
        let text = source.replace("    item.score\n", &format!("    {edit}\n"));
        if index == 0 {
            open(&mut client, &path, &text);
        } else {
            change(&mut client, &path, &text, index as u32 + 1);
        }
        let query = if method == "hover" && edit != "assert!(" {
            at(&path, &text, "let sum", 5)
        } else {
            let needle = format!("    {edit}\n");
            at(
                &path,
                &text,
                &needle,
                if method == "hover" { 5 } else { 4 + edit.len() },
            )
        };
        let reply = client.request(&format!("textDocument/{method}"), query);
        let result = &reply["result"];
        match method {
            "completion" => assert!(
                result
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["filterText"] == expected),
                "{edit}: {reply}"
            ),
            "signatureHelp" => {
                assert_eq!(
                    result["signatures"][0]["label"], expected,
                    "{edit}: {reply}"
                );
                if edit.starts_with("add(") {
                    assert_eq!(result["activeParameter"], 1);
                }
            }
            _ => assert!(
                result["contents"]["value"]
                    .as_str()
                    .is_some_and(|s| s.contains(expected)),
                "{edit}: {reply}"
            ),
        }
        let after = at(&path, &text, "let after", 4);
        let hover = client.request("textDocument/hover", after.clone());
        assert!(
            hover["result"]["contents"]["value"]
                .as_str()
                .is_some_and(|s| s.contains("after: i32")),
            "{edit}: {hover}"
        );
        let document = json!({"textDocument": {"uri": uri(&path)}});
        let tokens =
            decoded_tokens(&client.request("textDocument/semanticTokens/full", document.clone()));
        assert!(
            tokens.contains(&(after["position"]["line"].as_u64().unwrap(), 8, 5, 0)),
            "{edit}: {tokens:?}"
        );
        let hints = client.request("textDocument/inlayHint", document);
        assert!(
            hints["result"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint["position"]["line"] == after["position"]["line"]
                    && hint["label"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|part| part["value"] == "i32")),
            "{edit}: {hints}"
        );
        assert!(
            diagnostics(&client, &path)
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["severity"] == 1)
        );
    }
    change(&mut client, &path, &complete, 20);
    client.request("textDocument/hover", at(&path, &complete, "let after", 5));
    assert!(
        !diagnostics(&client, &path)
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["severity"] == 1)
    );
    client.shutdown();
}
