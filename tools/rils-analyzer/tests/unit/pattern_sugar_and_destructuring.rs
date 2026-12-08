use super::{HostContract, hint_text, json, position, test_server};

fn apply_edits(text: &str, edits: &[serde_json::Value]) -> String {
    let mut resolved: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let start = super::offset(
                text,
                edit["range"]["start"]["line"].as_u64().unwrap() as u32,
                edit["range"]["start"]["character"].as_u64().unwrap() as u32,
            );
            let end = super::offset(
                text,
                edit["range"]["end"]["line"].as_u64().unwrap() as u32,
                edit["range"]["end"]["character"].as_u64().unwrap() as u32,
            );
            (start, end, edit["newText"].as_str().unwrap())
        })
        .collect();
    resolved.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut result = text.to_owned();
    for (start, end, new_text) in resolved {
        result.replace_range(start..end, new_text);
    }
    result
}

#[test]
fn pattern_sugar_and_destructuring_provide_hover_goto_hints_and_rename() {
    let text = include_str!("../fixtures/pattern_sugar_and_destructuring.rils");
    let uri = "file:///pattern-sugar.rils".to_owned();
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

    // Hover checks across all pattern sites.
    for needle in [
        "pair_left",
        "pair_right",
        "unwrapped",
        "if_val",
        "popped",
        "k",
    ] {
        let offset = text.find(needle).unwrap();
        let hover = server.hover(&at(offset)).unwrap();
        assert!(
            hover.to_string().contains("i32"),
            "expected i32 hover for `{needle}`, got {hover}"
        );
    }

    // Goto-definition from a use back to its destructured binding.
    let use_offset = text.find("pair_right + pair_left").unwrap() + "pair_right + ".len();
    let def_offset = text.find("pair_left").unwrap();
    let [def_line, def_col] = position(text, def_offset);
    let definition = server.definition(&at(use_offset), false).unwrap();
    assert_eq!(definition["range"]["start"]["line"], def_line);
    assert_eq!(definition["range"]["start"]["character"], def_col);

    // Inlay type hints should appear for pattern bindings.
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
    let hint_labels: Vec<String> = hints.as_array().unwrap().iter().map(hint_text).collect();
    assert!(
        hint_labels
            .iter()
            .filter(|label| label.contains("i32"))
            .count()
            >= 5,
        "expected inlay hints on destructured bindings, got {hint_labels:?}"
    );

    // Rename local variable `x` in `let Point { mut x, y } = p;` -> `let Point { x: mut px, y } = p;`.
    let var_x_offset = text.find("let Point { mut x, y }").unwrap() + "let Point { mut ".len();
    let [var_line, var_col] = position(text, var_x_offset);
    let rename_var = server
        .rename(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": var_line, "character": var_col},
            "newName": "px"
        }))
        .unwrap();
    let var_edits = rename_var["changes"][&uri].as_array().unwrap();
    let renamed_var_text = apply_edits(text, var_edits);
    assert!(
        renamed_var_text.contains("let Point { x: mut px, y } = p;"),
        "{renamed_var_text}"
    );
    assert!(
        renamed_var_text.contains("px = px + y;"),
        "{renamed_var_text}"
    );
    // Inner `if let Point { mut x, .. }` shadows `x` and must remain untouched!
    assert!(
        renamed_var_text.contains("if let Point { mut x, .. } = Point { x: 5, y: 6 }"),
        "{renamed_var_text}"
    );

    // Rename struct field `x` -> `nx`: expands BOTH `let Point { mut x, y }` and `if let Point { mut x, .. }`!
    let field_x_offset = text.find("x: i32").unwrap();
    let [field_line, field_col] = position(text, field_x_offset);
    let rename_field = server
        .rename(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": field_line, "character": field_col},
            "newName": "nx"
        }))
        .unwrap();
    let field_edits = rename_field["changes"][&uri].as_array().unwrap();
    let renamed_field_text = apply_edits(text, field_edits);
    assert!(
        renamed_field_text.contains("nx: i32,"),
        "{renamed_field_text}"
    );
    assert!(
        renamed_field_text.contains("let Point { nx: mut x, y } = p;"),
        "{renamed_field_text}"
    );
    assert!(
        renamed_field_text.contains("if let Point { nx: mut x, .. } = Point { nx: 5, y: 6 }"),
        "{renamed_field_text}"
    );
}

#[test]
fn pattern_sugar_diagnostics_report_refutable_let_and_non_diverging_else() {
    let text = r#"
fn bad(opt: Option<i32>) -> i32 {
    let Some(a) = opt;
    let Some(b) = opt else {
        1
    };
    a + b
}
"#;
    let uri = "file:///pattern-sugar-diag.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    let analysis = server.documents[&uri].analysis.as_ref().unwrap();
    let messages: Vec<&str> = analysis
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("refutable pattern in local binding")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`else` clause of `let...else` does not diverge")),
        "{messages:?}"
    );
}
