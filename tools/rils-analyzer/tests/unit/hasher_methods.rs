use super::{HostContract, completion_named, json, position, test_server};

fn complete_after(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///hasher_methods.rils".to_owned();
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

fn signature_help_after(source: &str, marker: &str) -> serde_json::Value {
    let uri = "file:///hasher_methods_sig.rils".to_owned();
    let server = test_server(&uri, source, HostContract::new());
    let offset = source.find(marker).expect("marker") + marker.len();
    let [line, character] = position(source, offset);
    server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        }))
        .unwrap()
}

const ALL_WRITE_METHODS: &[&str] = &[
    "write",
    "write_u8",
    "write_u16",
    "write_u32",
    "write_u64",
    "write_u128",
    "write_usize",
    "write_i8",
    "write_i16",
    "write_i32",
    "write_i64",
    "write_i128",
    "write_isize",
    "write_length_prefix",
    "write_str",
];

#[test]
fn hasher_completions_include_all_methods_and_respect_mutability() {
    let std_mut = complete_after(
        "use core::hash::{DefaultHasher, Hasher};\nfn f(mut h: DefaultHasher) { h. }",
        "h.",
    );
    assert!(std_mut.iter().any(|item| completion_named(item, "finish")));
    for method in ALL_WRITE_METHODS {
        assert!(
            std_mut.iter().any(|item| completion_named(item, method)),
            "DefaultHasher mut completion should include `{method}`"
        );
    }

    let plain_items = complete_after("struct Plain { x: i32 }\nfn f(mut p: Plain) { p. }", "p.");
    for method in [
        "finish",
        "write",
        "write_u64",
        "write_length_prefix",
        "write_str",
    ] {
        assert!(
            !plain_items
                .iter()
                .any(|item| completion_named(item, method)),
            "non-Hasher type should omit Hasher method `{method}`"
        );
    }

    let hover_source = "use core::hash::{DefaultHasher, Hasher};\nfn f(mut h: DefaultHasher) { h.write_str(\"a\"); h.write_length_prefix(1usize); }";
    let uri = "file:///hasher_methods_hover.rils".to_owned();
    let server = test_server(&uri, hover_source, HostContract::new());
    for (marker, expected) in [("write_str", "&str"), ("write_length_prefix", "usize")] {
        let offset = hover_source.find(marker).expect("hover marker") + 1;
        let [line, character] = position(hover_source, offset);
        let hover = server
            .hover(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        let value = hover["contents"]["value"].as_str().unwrap_or_default();
        assert!(
            value.contains(marker) && value.contains(expected),
            "hover on `{marker}` should show signature containing `{expected}`, got {hover}"
        );
    }

    let custom_mut = complete_after(
        r#"
use core::hash::Hasher;
struct MyHasher { acc: u64 }
impl Hasher for MyHasher {
    fn finish(&self) -> u64 { self.acc }
    fn write(&mut self, _bytes: &[u8]) {}
}
fn f(mut h: MyHasher) { h. }
"#,
        "h.",
    );
    assert!(
        custom_mut
            .iter()
            .any(|item| completion_named(item, "finish"))
    );
    for method in ALL_WRITE_METHODS {
        assert!(
            custom_mut.iter().any(|item| completion_named(item, method)),
            "custom Hasher completion should include inherited default `{method}`"
        );
    }

    let generic_mut = complete_after(
        "use core::hash::Hasher;\nfn f<H: Hasher>(state: &mut H) { state. }",
        "state.",
    );
    assert!(
        generic_mut
            .iter()
            .any(|item| completion_named(item, "finish"))
    );
    for method in ALL_WRITE_METHODS {
        assert!(
            generic_mut
                .iter()
                .any(|item| completion_named(item, method)),
            "generic `H: Hasher` completion should include `{method}`"
        );
    }
}

#[test]
fn hasher_signature_help_shows_new_default_method_signatures() {
    let str_help = signature_help_after(
        "use core::hash::{DefaultHasher, Hasher};\nfn f(mut h: DefaultHasher) { h.write_str( }",
        "h.write_str(",
    );
    let str_label = str_help["signatures"][0]["label"]
        .as_str()
        .unwrap_or_default();
    assert!(
        str_label.contains("write_str") && str_label.contains("&str"),
        "unexpected write_str signature help: {str_help}"
    );

    let len_help = signature_help_after(
        "use core::hash::Hasher;\nfn f<H: Hasher>(state: &mut H) { state.write_length_prefix( }",
        "state.write_length_prefix(",
    );
    let len_label = len_help["signatures"][0]["label"]
        .as_str()
        .unwrap_or_default();
    assert!(
        len_label.contains("write_length_prefix") && len_label.contains("usize"),
        "unexpected write_length_prefix signature help: {len_help}"
    );
}
