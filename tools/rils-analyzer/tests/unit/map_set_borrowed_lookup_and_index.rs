use super::{HostContract, completion_named, json, position, test_server};

fn complete_after(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///map_set_borrowed_lookup_and_index.rils".to_owned();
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
    let uri = "file:///map_set_borrowed_lookup_and_index_sig.rils".to_owned();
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

#[test]
fn map_and_set_completions_respect_lookup_apis_and_key_bounds() {
    let hm_items = complete_after("fn f(mut m: HashMap<string, i32>) { m. }", "m.");
    for expected in ["get", "get_mut", "get_key_value", "get_cloned"] {
        assert!(
            hm_items.iter().any(|item| completion_named(item, expected)),
            "HashMap<string, i32> should complete `{expected}`"
        );
    }

    let bm_items = complete_after("fn f(mut m: BTreeMap<i32, i32>) { m. }", "m.");
    for expected in ["get", "get_mut", "get_key_value", "get_cloned"] {
        assert!(
            bm_items.iter().any(|item| completion_named(item, expected)),
            "BTreeMap<i32, i32> should complete `{expected}`"
        );
    }

    let hs_items = complete_after("fn f(mut s: HashSet<string>) { s. }", "s.");
    assert!(
        hs_items.iter().any(|item| completion_named(item, "get")),
        "HashSet<string> should complete `get`"
    );
    assert!(
        !hs_items
            .iter()
            .any(|item| completion_named(item, "get_mut")),
        "HashSet<string> must not complete `get_mut`"
    );

    let bs_items = complete_after("fn f(mut s: BTreeSet<i32>) { s. }", "s.");
    assert!(
        bs_items.iter().any(|item| completion_named(item, "get")),
        "BTreeSet<i32> should complete `get`"
    );
    assert!(
        !bs_items
            .iter()
            .any(|item| completion_named(item, "get_mut")),
        "BTreeSet<i32> must not complete `get_mut`"
    );

    // Unbounded custom key structs must not offer Hash/Eq/Ord-gated lookups.
    let raw_hm = complete_after(
        "struct Raw { x: i32 }\nfn f(mut m: HashMap<Raw, i32>) { m. }",
        "m.",
    );
    for gated in ["get", "get_mut", "get_key_value"] {
        assert!(
            !raw_hm.iter().any(|item| completion_named(item, gated)),
            "HashMap<Raw, i32> should omit `{gated}` when Raw lacks Eq + Hash"
        );
    }

    let raw_bm = complete_after(
        "struct Raw { x: i32 }\nfn f(mut m: BTreeMap<Raw, i32>) { m. }",
        "m.",
    );
    for gated in ["get", "get_mut", "get_key_value"] {
        assert!(
            !raw_bm.iter().any(|item| completion_named(item, gated)),
            "BTreeMap<Raw, i32> should omit `{gated}` when Raw lacks Ord"
        );
    }

    let raw_hs = complete_after("struct Raw { x: i32 }\nfn f(s: HashSet<Raw>) { s. }", "s.");
    assert!(
        !raw_hs.iter().any(|item| completion_named(item, "get")),
        "HashSet<Raw> should omit `get` when Raw lacks Eq + Hash"
    );

    let raw_bs = complete_after("struct Raw { x: i32 }\nfn f(s: BTreeSet<Raw>) { s. }", "s.");
    assert!(
        !raw_bs.iter().any(|item| completion_named(item, "get")),
        "BTreeSet<Raw> should omit `get` when Raw lacks Ord"
    );
}

#[test]
fn map_and_set_signature_help_projects_key_ref_and_chained_indexing_completes_value_members() {
    let help = signature_help_after(
        "struct Point { x: i32 }\nfn f(m: HashMap<string, Point>) { m.get( }",
        "m.get(",
    );
    let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
    assert!(
        label.contains("&str") && label.contains("Option<&Point>"),
        "unexpected HashMap::get signature help: {help}"
    );

    let kv_help = signature_help_after(
        "fn f(m: BTreeMap<string, i32>) { m.get_key_value( }",
        "m.get_key_value(",
    );
    let kv_label = kv_help["signatures"][0]["label"]
        .as_str()
        .unwrap_or_default();
    assert!(
        kv_label.contains("&str") && kv_label.contains("Option<(&string, &i32)>"),
        "unexpected BTreeMap::get_key_value signature help: {kv_help}"
    );

    let indexed_items = complete_after(
        r#"
struct Point {
    x: i32,
    y: i32,
}
impl Point {
    fn sum(&self) -> i32 { self.x + self.y }
}
fn f(m: HashMap<string, Point>) {
    m["a"].
}
"#,
        r#"m["a"]."#,
    );
    for expected in ["x", "y", "sum"] {
        assert!(
            indexed_items
                .iter()
                .any(|item| completion_named(item, expected)),
            "m[\"a\"]. should complete `{expected}`"
        );
    }

    let nested_items = complete_after(
        r#"
fn f(mut nested: BTreeMap<string, HashMap<i32, Vec<i32>>>) {
    nested["top"][&1].
}
"#,
        r#"nested["top"][&1]."#,
    );
    for expected in ["len", "push", "pop"] {
        assert!(
            nested_items
                .iter()
                .any(|item| completion_named(item, expected)),
            "nested[\"top\"][&1]. should complete `{expected}`"
        );
    }
}
