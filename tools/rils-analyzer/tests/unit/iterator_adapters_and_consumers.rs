use super::{HostContract, completion_named, json, position, test_server};

fn complete_after(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///iterator_adapters_and_consumers.rils".to_owned();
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
fn iterator_completions_filter_conditional_native_defaults() {
    let owned_i32 = complete_after("fn f(v: Vec<i32>) { let it = v.into_iter(); it. }", "it.");
    for expected in [
        "zip",
        "chain",
        "flat_map",
        "take_while",
        "skip_while",
        "min",
        "max",
        "sum",
        "reduce",
        "find_map",
        "partition",
        "any",
        "all",
        "find",
        "position",
    ] {
        assert!(
            owned_i32
                .iter()
                .any(|item| completion_named(item, expected)),
            "Vec<i32>::into_iter() should offer `{expected}`"
        );
    }
    for forbidden in ["copied", "cloned", "flatten"] {
        assert!(
            !owned_i32
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "Vec<i32>::into_iter() should omit `{forbidden}`"
        );
    }

    let owned_f64 = complete_after("fn f(v: Vec<f64>) { let it = v.into_iter(); it. }", "it.");
    for forbidden in ["min", "max", "copied", "cloned", "flatten"] {
        assert!(
            !owned_f64
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "Vec<f64>::into_iter() should omit `{forbidden}`"
        );
    }

    let ref_i32 = complete_after("fn f(v: Vec<i32>) { let it = v.iter(); it. }", "it.");
    for expected in ["copied", "cloned"] {
        assert!(
            ref_i32.iter().any(|item| completion_named(item, expected)),
            "Vec<i32>::iter() should offer `{expected}`"
        );
    }

    let ref_string = complete_after("fn f(v: Vec<string>) { let it = v.iter(); it. }", "it.");
    assert!(
        ref_string
            .iter()
            .any(|item| completion_named(item, "cloned")),
        "Vec<string>::iter() should offer `cloned`"
    );
    assert!(
        !ref_string
            .iter()
            .any(|item| completion_named(item, "copied")),
        "Vec<string>::iter() should omit `copied`"
    );

    let ref_plain = complete_after(
        "struct Plain { x: i32 } fn f(v: Vec<Plain>) { let it = v.iter(); it. }",
        "it.",
    );
    for forbidden in ["copied", "cloned", "min", "max", "flatten"] {
        assert!(
            !ref_plain
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "Vec<Plain>::iter() should omit `{forbidden}`"
        );
    }

    let nested = complete_after(
        "fn f(v: Vec<Vec<i32>>) { let it = v.into_iter(); it. }",
        "it.",
    );
    assert!(
        nested.iter().any(|item| completion_named(item, "flatten")),
        "Vec<Vec<i32>>::into_iter() should offer `flatten`"
    );
}

#[test]
fn iterator_adapters_and_sum_hover_and_module_completion() {
    let source = r#"
use core::iter::Sum;

fn demo(a: Vec<i32>, b: Vec<string>) {
    let copied_it = a.iter().copied();
    let cloned_it = b.iter().cloned();
    let zipped_it = a.iter().zip(b.iter());
    let _ = (copied_it, cloned_it, zipped_it);
}
"#;
    let uri = "file:///iterator_hover.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());

    let copied_hover = hover_markdown_at(&server, &uri, source, source.find("copied_it").unwrap());
    assert!(
        copied_hover
            .as_deref()
            .is_some_and(|md| md.contains("Iter<i32>")),
        "expected Iter<i32> hover, got: {copied_hover:?}"
    );
    let cloned_hover = hover_markdown_at(&server, &uri, source, source.find("cloned_it").unwrap());
    assert!(
        cloned_hover
            .as_deref()
            .is_some_and(|md| md.contains("Iter<string>")),
        "expected Iter<string> hover, got: {cloned_hover:?}"
    );
    let zipped_hover = hover_markdown_at(&server, &uri, source, source.find("zipped_it").unwrap());
    assert!(
        zipped_hover
            .as_deref()
            .is_some_and(|md| md.contains("Iter<(&i32, &string)>")),
        "expected Iter<(&i32, &string)> hover, got: {zipped_hover:?}"
    );

    let iter_mod = complete_after("use core::iter::", "core::iter::");
    assert!(
        iter_mod.iter().any(|item| completion_named(item, "Sum")),
        "core::iter:: should offer `Sum`"
    );
}
