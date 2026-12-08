use super::{HostContract, completion_named, hint_text, json, position, test_server};

#[test]
fn macro_delimiters_and_builtins_support_completion_hover_signatures_navigation_and_hygiene() {
    let text = include_str!("../fixtures/macro_delimiters_and_builtins.rils");
    let uri = "file:///macro-delimiters-and-builtins.rils".to_owned();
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

    // 1. Unqualified completion includes all new built-in macros with docs and no synthetic `#rils_*` names.
    let items = server
        .completion(&at(text.find("let values").unwrap()))
        .unwrap();
    let arr = items.as_array().unwrap();
    for macro_label in ["vec!", "matches!", "assert_eq!", "assert_ne!"] {
        let item = arr
            .iter()
            .find(|item| completion_named(item, macro_label))
            .unwrap_or_else(|| panic!("missing `{macro_label}` in completion: {items}"));
        assert!(
            item["documentation"]["value"]
                .as_str()
                .is_some_and(|doc| !doc.is_empty()),
            "expected docs for `{macro_label}`: {item}"
        );
    }
    assert!(
        arr.iter()
            .all(|item| !item["label"].as_str().unwrap_or("").starts_with("#rils_")),
        "synthetic `#rils_*` name leaked into completion: {items}"
    );

    // 2. Hover works for all built-in macros and bracket/brace user macro invocations.
    for (needle, expected) in [
        ("vec![1, 2, 3]", "macro vec!"),
        ("matches!(opt", "macro matches!"),
        ("assert_eq!(values", "macro assert_eq!"),
        ("assert_ne!{ zeros", "macro assert_ne!"),
        ("pair_sum![3, 4]", "macro pair_sum!"),
        ("pair_sum!{ 5, 6 }", "macro pair_sum!"),
    ] {
        let hover = server.hover(&at(text.find(needle).unwrap())).unwrap();
        assert!(
            hover.to_string().contains(expected),
            "expected `{expected}` hover at `{needle}`, got {hover}"
        );
    }

    // 3. Signature help across (), [], {}, and `;` repeat form.
    let vec_list_sig = server
        .signature_help(&at(text.find("vec![1, ").unwrap() + "vec![1, ".len()))
        .unwrap();
    assert_eq!(vec_list_sig["activeSignature"], 0, "{vec_list_sig}");
    assert!(
        vec_list_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("vec![") && label.contains("-> Vec<T>")),
        "{vec_list_sig}"
    );

    let vec_repeat_sig = server
        .signature_help(&at(text.find("vec![0; ").unwrap() + "vec![0; ".len()))
        .unwrap();
    assert_eq!(vec_repeat_sig["activeSignature"], 1, "{vec_repeat_sig}");
    assert_eq!(vec_repeat_sig["activeParameter"], 1, "{vec_repeat_sig}");
    assert!(
        vec_repeat_sig["signatures"][1]["label"]
            .as_str()
            .is_some_and(|label| label.contains("count: usize")),
        "{vec_repeat_sig}"
    );

    let matches_sig = server
        .signature_help(&at(
            text.find("matches!(opt, ").unwrap() + "matches!(opt, ".len()
        ))
        .unwrap();
    assert_eq!(matches_sig["activeParameter"], 1, "{matches_sig}");
    assert!(
        matches_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("matches!") && label.contains("-> bool")),
        "{matches_sig}"
    );

    let assert_eq_sig = server
        .signature_help(&at(text.find("assert_eq!(values.len(), 3usize, ").unwrap()
            + "assert_eq!(values.len(), 3usize, ".len()))
        .unwrap();
    assert_eq!(assert_eq_sig["activeParameter"], 2, "{assert_eq_sig}");
    assert!(
        assert_eq_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("assert_eq!") && label.contains("template?: &str")),
        "{assert_eq_sig}"
    );

    let assert_ne_sig = server
        .signature_help(&at(
            text.find("assert_ne!{ zeros.len(), ").unwrap() + "assert_ne!{ zeros.len(), ".len()
        ))
        .unwrap();
    assert_eq!(assert_ne_sig["activeParameter"], 1, "{assert_ne_sig}");
    assert!(
        assert_ne_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("assert_ne!") && label.contains("right: T")),
        "{assert_ne_sig}"
    );

    let user_bracket_sig = server
        .signature_help(&at(
            text.find("pair_sum![3, ").unwrap() + "pair_sum![3, ".len()
        ))
        .unwrap();
    assert_eq!(user_bracket_sig["activeParameter"], 1, "{user_bracket_sig}");
    assert!(
        user_bracket_sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("pair_sum![$a:expr, $b:expr]")),
        "{user_bracket_sig}"
    );

    // 4. Go-to-definition and find-references work across (), [], {} invocations.
    let def_offset = text.find("pair_sum {").unwrap();
    let [def_line, def_col] = position(text, def_offset);
    for call in ["pair_sum!(1, 2)", "pair_sum![3, 4]", "pair_sum!{ 5, 6 }"] {
        let def = server
            .definition(&at(text.find(call).unwrap()), false)
            .unwrap();
        assert_eq!(def["range"]["start"]["line"], def_line, "{call}");
        assert_eq!(def["range"]["start"]["character"], def_col, "{call}");
    }
    let refs = server
        .references(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": def_line, "character": def_col},
            "context": {"includeDeclaration": true}
        }))
        .unwrap();
    assert_eq!(refs.as_array().unwrap().len(), 4, "{refs}");

    // 5. Inlay hints cover user bindings (`Vec<i32>`, `bool`) and never leak synthetic macro locals.
    let end = position(text, text.len());
    let hints = server
        .inlay_hints(
            &json!({
                "textDocument": {"uri": uri},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": end[0], "character": end[1]}
                }
            }),
            false,
        )
        .unwrap();
    let labels: Vec<String> = hints.as_array().unwrap().iter().map(hint_text).collect();
    assert!(
        labels.iter().any(|label| label.contains("Vec<i32>")),
        "expected Vec<i32> inlay hint, got {labels:?}"
    );
    assert!(
        labels.iter().any(|label| label.contains("bool")),
        "expected bool inlay hint, got {labels:?}"
    );
    for hint in hints.as_array().unwrap() {
        let line = hint["position"]["line"].as_u64().unwrap() as u32;
        let assert_eq_line = position(text, text.find("assert_eq!").unwrap())[0];
        let assert_ne_line = position(text, text.find("assert_ne!").unwrap())[0];
        assert_ne!(
            line, assert_eq_line,
            "unexpected inlay hint on assert_eq!: {hint}"
        );
        assert_ne!(
            line, assert_ne_line,
            "unexpected inlay hint on assert_ne!: {hint}"
        );
    }
}

#[test]
fn unfinished_bracket_and_brace_macros_keep_hover_and_signature_help() {
    let text = "fn f(a: i32) {\n    let _ = vec![a, \n}\n";
    let uri = "file:///unfinished-vec.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let vec_pos = position(text, text.find("vec!").unwrap());
    let hover = server
        .hover(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": vec_pos[0], "character": vec_pos[1]}
        }))
        .unwrap();
    assert!(
        hover.to_string().contains("macro vec!"),
        "expected recovered hover on unfinished vec![, got {hover}"
    );
    let end_pos = position(text, text.find("vec![a, ").unwrap() + "vec![a, ".len());
    let sig = server
        .signature_help(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": end_pos[0], "character": end_pos[1]}
        }))
        .unwrap();
    assert!(
        sig["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("vec![")),
        "expected signature help on unfinished vec![, got {sig}"
    );

    let brace_text = "fn g(a: i32) {\n    assert_eq!{a, }\n}\n";
    let brace_uri = "file:///unfinished-assert-eq.rils".to_owned();
    let brace_server = test_server(&brace_uri, brace_text, HostContract::new());
    let eq_pos = position(brace_text, brace_text.find("assert_eq!").unwrap());
    let eq_hover = brace_server
        .hover(&json!({
            "textDocument": {"uri": brace_uri},
            "position": {"line": eq_pos[0], "character": eq_pos[1]}
        }))
        .unwrap();
    assert!(
        eq_hover.to_string().contains("macro assert_eq!"),
        "expected recovered hover on unfinished assert_eq!{{, got {eq_hover}"
    );
}
