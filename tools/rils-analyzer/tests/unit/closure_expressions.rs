use super::{HostContract, diagnostics, hint_text, json, position, test_server};

#[test]
fn closure_expressions_provide_inlay_hints_hover_and_rename() {
    let text = concat!(
        "fn to_args(items: &[&str]) -> Vec<string> {\n",
        "    items.iter().map(|item| item.to_string()).collect()\n",
        "}\n",
        "\n",
        "fn demo() -> i32 {\n",
        "    let add: fn(i32, i32) -> i32 = |left, right| left + right;\n",
        "    let base = 10;\n",
        "    let shifted = move |delta: i32| base + delta;\n",
        "    add(shifted(1), 2)\n",
        "}\n",
    );
    let uri = "file:///closure-expressions.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let document = &server.documents[&uri];
    let errors = diagnostics(text, &document.analysis);
    assert!(errors.is_empty(), "{errors:?}");

    let hints = server
        .inlay_hints(
            &json!({
                "textDocument": {"uri": uri},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 12, "character": 0}
                }
            }),
            false,
        )
        .unwrap();
    let hint_labels: Vec<String> = hints.as_array().unwrap().iter().map(hint_text).collect();
    assert!(
        hint_labels.iter().any(|label| label.contains("&&str")),
        "expected inferred closure parameter inlay hint for `item`: {hint_labels:?}"
    );
    assert!(
        hint_labels.iter().any(|label| label.contains("i32")),
        "expected inferred closure parameter inlay hints for `left`/`right`: {hint_labels:?}"
    );

    let item_offset = text.find("|item|").unwrap() + 1;
    let item_pos = position(text, item_offset);
    let hover = server
        .hover(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": item_pos[0], "character": item_pos[1]}
        }))
        .unwrap();
    let hover_text = hover["contents"]["value"].as_str().unwrap_or_default();
    assert!(
        hover_text.contains("item") && hover_text.contains("&str"),
        "expected hover on closure parameter `item`: {hover}"
    );

    let renamed = server
        .rename(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": item_pos[0], "character": item_pos[1]},
            "newName": "entry"
        }))
        .unwrap();
    let edits = renamed["changes"][&uri].as_array().unwrap();
    assert_eq!(
        edits.len(),
        2,
        "expected rename of closure param to update declaration and body usage: {edits:?}"
    );
}

#[test]
fn closure_expressions_report_diagnostics_for_uninferred_and_use_after_move() {
    let text = concat!(
        "fn bad() {\n",
        "    let _f = |x| x;\n",
        "    let s = \"hi\".to_string();\n",
        "    let g = move || s.len();\n",
        "    let _n = s.len();\n",
        "    let _m = g();\n",
        "}\n",
    );
    let uri = "file:///closure-errors.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let document = &server.documents[&uri];
    let errors = diagnostics(text, &document.analysis);
    assert!(
        errors.len() >= 2,
        "expected diagnostics for uninferred closure param and use-after-move: {errors:?}"
    );
    assert!(
        errors.iter().any(|diag| diag["message"]
            .as_str()
            .unwrap_or_default()
            .contains("moved")),
        "expected use-after-move diagnostic: {errors:?}"
    );
}
