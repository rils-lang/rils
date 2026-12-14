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

    // Inlay type hints should appear for pattern bindings, with no duplicate positions.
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
    let hint_items = hints.as_array().unwrap();
    let mut seen_positions = std::collections::HashSet::new();
    for hint in hint_items {
        let pos = (
            hint["position"]["line"].as_u64().unwrap(),
            hint["position"]["character"].as_u64().unwrap(),
        );
        assert!(
            seen_positions.insert(pos),
            "duplicate inlay hint at {pos:?}: {hint_items:?}"
        );
    }
    let hint_labels: Vec<String> = hint_items.iter().map(hint_text).collect();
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

#[test]
fn if_let_and_destructuring_emit_single_inlay_hint_and_recover_without_braces() {
    let complete = r#"
fn test_method(a: &str, b: &str) -> Result<(), string> {
    let _ = (a, b);
    Err("boom".to_string())
}

fn main() -> () {
    let (annotated_a, annotated_b): (i32, string) = (1, "ok".to_string());
    let _ = (annotated_a, annotated_b);
    if let Err(err) = test_method("test", "test_arg") {
        let _ = err;
    }
}
"#;
    let uri = "file:///if-let-single-hint.rils".to_owned();
    let server = test_server(&uri, complete, HostContract::new());
    let end = position(complete, complete.len());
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
    let hint_items = hints.as_array().unwrap();
    let err_end = complete.find("Err(err)").unwrap() + "Err(err".len();
    let [err_line, err_col] = position(complete, err_end);
    let err_hints: Vec<String> = hint_items
        .iter()
        .filter(|h| h["position"]["line"] == err_line && h["position"]["character"] == err_col)
        .map(hint_text)
        .collect();
    assert_eq!(err_hints, vec![": string"]);
    assert_eq!(
        hint_items.len(),
        1,
        "annotated destructuring `let` must not emit hints and `if let` must emit only once: {hint_items:?}"
    );

    // Incomplete `if let` before `{}` is typed still infers `err: string` via editor recovery.
    let incomplete = r#"
fn test_method(a: &str, b: &str) -> Result<(), string> {
    let _ = (a, b);
    Err("boom".to_string())
}

fn main() -> () {
    if let Err(err) = test_method("test", "test_arg")
}
"#;
    let incomplete_uri = "file:///if-let-incomplete.rils".to_owned();
    let server = test_server(&incomplete_uri, incomplete, HostContract::new());
    assert!(
        server.documents[&incomplete_uri].analysis.is_err(),
        "strict parse must still report missing braces"
    );
    let err_offset = incomplete.find("Err(err)").unwrap() + "Err(".len();
    let [hover_line, hover_col] = position(incomplete, err_offset);
    let hover = server
        .hover(&json!({
            "textDocument": {"uri": incomplete_uri},
            "position": {"line": hover_line, "character": hover_col}
        }))
        .unwrap();
    assert!(
        hover.to_string().contains("let err: string"),
        "expected recovered hover for `err`, got {hover}"
    );

    let end = position(incomplete, incomplete.len());
    let hints = server
        .inlay_hints(
            &json!({
                "textDocument": {"uri": incomplete_uri},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": end[0], "character": end[1]}
                }
            }),
            false,
        )
        .unwrap();
    let labels: Vec<String> = hints.as_array().unwrap().iter().map(hint_text).collect();
    assert_eq!(labels, vec![": string"]);
}

#[test]
fn empty_and_incomplete_match_recover_scrutinee_hover_and_pattern_types() {
    let empty_match = r#"
fn run_grep(path: &str) {
    match std::fs::read_to_string(path) {}
}
"#;
    let uri = "file:///empty-match.rils".to_owned();
    let server = test_server(&uri, empty_match, HostContract::new());
    assert!(
        server.documents[&uri].analysis.is_err(),
        "strict parse must still reject empty match"
    );
    let fn_offset = empty_match.find("read_to_string").unwrap();
    let [line, col] = position(empty_match, fn_offset);
    let hover = server
        .hover(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": line, "character": col}
        }))
        .unwrap();
    assert!(
        hover.to_string().contains("read_to_string"),
        "expected recovered hover on scrutinee call inside empty match, got {hover}"
    );

    let partial_arm = r#"
fn run_grep(path: &str) {
    match std::fs::read_to_string(path) {
        Ok(content)
    }
}
"#;
    let partial_uri = "file:///partial-match-arm.rils".to_owned();
    let server = test_server(&partial_uri, partial_arm, HostContract::new());
    assert!(server.documents[&partial_uri].analysis.is_err());
    let content_offset = partial_arm.find("content").unwrap();
    let [line, col] = position(partial_arm, content_offset);
    let hover = server
        .hover(&json!({
            "textDocument": {"uri": partial_uri},
            "position": {"line": line, "character": col}
        }))
        .unwrap();
    assert!(
        hover.to_string().contains("let content: string"),
        "expected recovered hover for incomplete match arm binding, got {hover}"
    );
}

#[test]
fn builtin_module_hover_and_use_alias_path_completion_work() {
    let source = r#"
use std::fs;
use std::fs as files;

fn run(path: &str) {
    let _ = std::fs::read_to_string(path);
    let _ = fs::read_to_string(path);
    let _ = files::read_to_string(path);
}
"#;
    let uri = "file:///module-hover.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let at = |offset: usize| {
        let [line, character] = position(source, offset);
        json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
    };

    // Hover `std` and `fs` in `std::fs::read_to_string`.
    let std_offset = source.find("std::fs::read_to_string").unwrap();
    let std_hover = server.hover(&at(std_offset)).unwrap().to_string();
    assert!(
        std_hover.contains("mod std") && std_hover.contains("Host and platform APIs"),
        "unexpected `std` hover: {std_hover}"
    );

    let fs_in_qualified = std_offset + "std::".len();
    let fs_hover = server.hover(&at(fs_in_qualified)).unwrap().to_string();
    assert!(
        fs_hover.contains("mod fs") && fs_hover.contains("std::fs"),
        "unexpected `std::fs` hover: {fs_hover}"
    );

    // Hover `fs` in `use std::fs;` and in aliased `fs::read_to_string` / `files::read_to_string`.
    let fs_in_use = source.find("use std::fs;").unwrap() + "use std::".len();
    let use_fs_hover = server.hover(&at(fs_in_use)).unwrap().to_string();
    assert!(
        use_fs_hover.contains("mod fs") && use_fs_hover.contains("std::fs"),
        "unexpected `use std::fs` hover: {use_fs_hover}"
    );

    let fs_alias_offset = source.find("fs::read_to_string").unwrap();
    let alias_hover = server.hover(&at(fs_alias_offset)).unwrap().to_string();
    assert!(
        alias_hover.contains("mod fs") && alias_hover.contains("std::fs"),
        "unexpected aliased `fs::` hover: {alias_hover}"
    );

    let files_alias_offset = source.find("files::read_to_string").unwrap();
    let files_hover = server.hover(&at(files_alias_offset)).unwrap().to_string();
    assert!(
        files_hover.contains("mod fs") && files_hover.contains("std::fs"),
        "unexpected `files::` hover: {files_hover}"
    );

    // `use std::fs;` / grouped `use` / renamed `use` / function-local `use` completion while typing `::`.
    for (case, text, needle) in [
        (
            "plain use",
            "use std::fs;\nfn main() {\n    fs::\n}\n",
            "fs::",
        ),
        (
            "renamed use",
            "use std::fs as files;\nfn main() {\n    files::\n}\n",
            "files::",
        ),
        (
            "grouped use",
            "use std::{fs, io};\nfn main() {\n    fs::\n}\n",
            "fs::",
        ),
        (
            "local use",
            "fn other() { use core::cmp as fs; }\nfn main() {\n    use std::fs;\n    fs::\n}\n",
            "fs::",
        ),
    ] {
        let comp_uri = format!("file:///alias-completion-{}.rils", case.replace(' ', "-"));
        let server = test_server(&comp_uri, text, HostContract::new());
        let cursor = text.rfind(needle).unwrap() + needle.len();
        let [line, character] = position(text, cursor);
        let items = server
            .completion(&json!({
                "textDocument": {"uri": comp_uri},
                "position": {"line": line, "character": character}
            }))
            .unwrap();
        let labels: Vec<&str> = items
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect();
        assert!(
            labels.contains(&"read_to_string") && labels.contains(&"write"),
            "case `{case}` expected `std::fs` completions, got {labels:?}"
        );
    }
}
