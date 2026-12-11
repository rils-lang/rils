use super::{HostContract, completion_named, json, position, test_server};

fn complete_after(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///string_parse_methods_and_deref.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let offset = source.find(marker).expect("marker") + marker.len();
    let [line, character] = position(source, offset);
    server
        .completion(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn hover_markdown_at(
    server: &super::Server,
    uri: &str,
    source: &str,
    offset: usize,
) -> Option<String> {
    let [line, character] = position(source, offset);
    server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .ok()
        .and_then(|value| {
            value
                .pointer("/contents/value")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
}

#[test]
fn string_and_str_completions_flow_through_deref_and_include_new_methods() {
    let owned_items = complete_after("fn f(mut s: string) { s. }", "s.");
    for expected in [
        "capacity",
        "reserve",
        "shrink_to_fit",
        "pop",
        "truncate",
        "insert",
        "insert_str",
        "remove",
        "split_off",
        "retain",
        "as_str",
        "as_bytes",
        "split_whitespace",
        "rsplit",
        "rsplit_once",
        "char_indices",
        "match_indices",
        "is_char_boundary",
        "floor_char_boundary",
        "ceil_char_boundary",
        "parse",
        "len",
        "contains",
    ] {
        assert!(
            owned_items
                .iter()
                .any(|item| completion_named(item, expected)),
            "string completion should include `{expected}`"
        );
    }

    let str_items = complete_after("fn f(s: &str) { s. }", "s.");
    for expected in [
        "as_bytes",
        "split_whitespace",
        "rsplit",
        "rsplit_once",
        "char_indices",
        "match_indices",
        "is_char_boundary",
        "floor_char_boundary",
        "ceil_char_boundary",
        "parse",
        "len",
    ] {
        assert!(
            str_items
                .iter()
                .any(|item| completion_named(item, expected)),
            "&str completion should include `{expected}`"
        );
    }
    for forbidden in ["push", "pop", "truncate", "retain", "split_off"] {
        assert!(
            !str_items
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "&str completion should omit `{forbidden}`"
        );
    }

    let custom_deref = complete_after(
        r#"
use core::ops::Deref;
struct MyText { inner: string }
impl Deref for MyText {
    type Target = str;
    fn deref(&self) -> &str { self.inner.as_str() }
}
fn f(t: MyText) { t. }
"#,
        "t.",
    );
    for expected in [
        "len",
        "as_bytes",
        "parse",
        "split_whitespace",
        "rsplit_once",
    ] {
        assert!(
            custom_deref
                .iter()
                .any(|item| completion_named(item, expected)),
            "custom Deref<Target = str> should offer `{expected}`"
        );
    }
}

#[test]
fn core_str_and_num_module_completions_and_deref_hover_signature_help() {
    for (prefix, expected) in [
        (
            "use core::str::",
            &["FromStr", "ParseBoolError", "ParseCharError"][..],
        ),
        (
            "use std::str::",
            &["FromStr", "ParseBoolError", "ParseCharError"][..],
        ),
        (
            "use core::num::",
            &[
                "ParseIntError",
                "ParseFloatError",
                "TryFromIntError",
                "TryFromFloatError",
            ][..],
        ),
        (
            "use std::num::",
            &[
                "ParseIntError",
                "ParseFloatError",
                "TryFromIntError",
                "TryFromFloatError",
            ][..],
        ),
    ] {
        let items = complete_after(prefix, prefix);
        for name in expected {
            assert!(
                items.iter().any(|item| completion_named(item, name)),
                "`{prefix}` should offer `{name}`"
            );
        }
    }

    let source = r#"
fn f(mut s: string) {
    let parsed = s.parse::<i32>();
    let bytes = s.as_bytes();
    let split = s.rsplit_once(",");
    s.insert_str(0usize, "x");
    let _ = (parsed, bytes, split);
}
"#;
    let uri = "file:///string_hover_sig.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let parsed_offset = source.find("parsed =").expect("parsed");
    let parsed_hover = hover_markdown_at(&server, &uri, source, parsed_offset).expect("hover");
    assert!(
        parsed_hover.contains("Result<i32, ParseIntError>"),
        "expected Result<i32, ParseIntError> hover, got: {parsed_hover}"
    );
    let bytes_offset = source.find("bytes =").expect("bytes");
    let bytes_hover = hover_markdown_at(&server, &uri, source, bytes_offset).expect("hover");
    assert!(
        bytes_hover.contains("&[u8]"),
        "expected &[u8] hover, got: {bytes_hover}"
    );

    let sig_source = r#"
fn f(s: string) {
    let _ = s.rsplit_once(
}
"#;
    let sig_uri = "file:///string_sig_help.rils".to_owned();
    let sig_server = test_server(&sig_uri, sig_source, HostContract::new());
    let open = sig_source.find("rsplit_once(").expect("call") + "rsplit_once(".len();
    let [line, character] = position(sig_source, open);
    let sig = sig_server
        .signature_help(&json!({
            "textDocument": { "uri": sig_uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
    let label = sig
        .pointer("/signatures/0/label")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        label.contains("rsplit_once") && label.contains("&str"),
        "expected rsplit_once signature help through Deref<Target = str>, got: {sig}"
    );
}
