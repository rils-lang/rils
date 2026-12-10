use super::{
    CompilationSession, Connection, HashMap, HashSet, HostContexts, HostContract, Server,
    completion_named, json, position, test_server,
};

fn dot_completions(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///collection-traits-completion.rils".to_owned();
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

#[test]
fn collection_traits_and_methods_surface_in_completion_hover_and_signature_help() {
    // 1. HashMap<i32, string> completions
    let hm_items = dot_completions(
        "use core::collections::HashMap; fn f(mut m: HashMap<i32, string>) { m. }",
        "m.",
    );
    for expected in ["keys", "values", "values_mut", "retain", "clone", "eq"] {
        assert!(
            hm_items.iter().any(|item| completion_named(item, expected)),
            "missing `HashMap<i32, string>.{expected}` in {hm_items:?}"
        );
    }

    // 2. BTreeMap<i32, string> completions
    let bm_items = dot_completions(
        "use core::collections::BTreeMap; fn f(mut m: BTreeMap<i32, string>) { m. }",
        "m.",
    );
    for expected in [
        "keys",
        "values",
        "values_mut",
        "pop_first",
        "pop_last",
        "retain",
        "clone",
        "eq",
    ] {
        assert!(
            bm_items.iter().any(|item| completion_named(item, expected)),
            "missing `BTreeMap<i32, string>.{expected}` in {bm_items:?}"
        );
    }

    // 3. HashSet<i32> & BTreeSet<i32> completions
    let hs_items = dot_completions(
        "use core::collections::HashSet; fn f(mut s: HashSet<i32>) { s. }",
        "s.",
    );
    for expected in ["retain", "clone", "eq"] {
        assert!(
            hs_items.iter().any(|item| completion_named(item, expected)),
            "missing `HashSet<i32>.{expected}` in {hs_items:?}"
        );
    }

    let bs_items = dot_completions(
        "use core::collections::BTreeSet; fn f(mut s: BTreeSet<i32>) { s. }",
        "s.",
    );
    for expected in ["pop_first", "pop_last", "retain", "clone", "eq"] {
        assert!(
            bs_items.iter().any(|item| completion_named(item, expected)),
            "missing `BTreeSet<i32>.{expected}` in {bs_items:?}"
        );
    }

    // 4. BinaryHeap<i32> offers peek, retain, clone, and omits eq (no PartialEq on BinaryHeap)
    let hp_items = dot_completions(
        "use core::collections::BinaryHeap; fn f(mut h: BinaryHeap<i32>) { h. }",
        "h.",
    );
    for expected in ["peek", "retain", "clone"] {
        assert!(
            hp_items.iter().any(|item| completion_named(item, expected)),
            "missing `BinaryHeap<i32>.{expected}` in {hp_items:?}"
        );
    }
    assert!(
        !hp_items.iter().any(|item| completion_named(item, "eq")),
        "BinaryHeap<i32> should not offer `eq`: {hp_items:?}"
    );

    // 5. Conditional bound filtering on Plain (no Clone/Eq/Hash/Ord)
    let hm_plain = dot_completions(
        "use core::collections::HashMap; struct Plain { x: i32 } fn f(mut m: HashMap<Plain, i32>) { m. }",
        "m.",
    );
    for expected in ["keys", "values", "values_mut", "retain"] {
        assert!(
            hm_plain.iter().any(|item| completion_named(item, expected)),
            "HashMap<Plain, i32> should still offer `{expected}`"
        );
    }
    for forbidden in ["clone", "eq"] {
        assert!(
            !hm_plain
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "HashMap<Plain, i32> should omit `{forbidden}`"
        );
    }

    let bm_plain = dot_completions(
        "use core::collections::BTreeMap; struct Plain { x: i32 } fn f(mut m: BTreeMap<Plain, Plain>) { m. }",
        "m.",
    );
    for expected in [
        "keys",
        "values",
        "values_mut",
        "pop_first",
        "pop_last",
        "retain",
    ] {
        assert!(
            bm_plain.iter().any(|item| completion_named(item, expected)),
            "BTreeMap<Plain, Plain> should still offer `{expected}`"
        );
    }
    for forbidden in ["clone", "eq"] {
        assert!(
            !bm_plain
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "BTreeMap<Plain, Plain> should omit `{forbidden}`"
        );
    }

    let hp_plain = dot_completions(
        "use core::collections::BinaryHeap; struct Plain { x: i32 } fn f(mut h: BinaryHeap<Plain>) { h. }",
        "h.",
    );
    assert!(
        hp_plain.iter().any(|item| completion_named(item, "peek")),
        "BinaryHeap<Plain> should offer `peek`"
    );
    for forbidden in ["retain", "clone"] {
        assert!(
            !hp_plain
                .iter()
                .any(|item| completion_named(item, forbidden)),
            "BinaryHeap<Plain> should omit `{forbidden}`"
        );
    }

    // 6. Hover on new methods
    let hover_source = r#"
        use core::collections::{BTreeMap, BinaryHeap, HashMap};
        fn keep_map(_k: &i32, _v: &mut i32) -> bool { true }
        fn demo(mut hm: HashMap<i32, i32>, mut bm: BTreeMap<i32, i32>, h: BinaryHeap<i32>) {
            let _ = hm.keys();
            hm.retain(keep_map);
            let _ = bm.pop_first();
            let _ = h.peek();
        }
    "#;
    let uri = "file:///collection-traits-hover.rils".to_owned();
    let (connection, _client) = Connection::memory();
    let mut server = Server {
        connection,
        documents: HashMap::new(),
        workspace_documents: HashSet::new(),
        project_paths: Default::default(),
        hosts: HostContexts::default(),
        projects: Vec::new(),
        compilation: CompilationSession::default(),
        next_source_id: 1,
    };
    server
        .update_document(uri.clone(), hover_source.to_owned())
        .unwrap();

    for (marker, expected) in [
        ("hm.keys", "fn keys"),
        ("hm.retain", "fn retain"),
        ("bm.pop_first", "fn pop_first"),
        ("h.peek", "fn peek"),
    ] {
        let offset = hover_source.find(marker).unwrap() + marker.find('.').unwrap() + 1;
        let [line, character] = position(hover_source, offset);
        let hover = server
            .hover(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        let text = hover
            .pointer("/contents/value")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert!(
            text.contains(expected),
            "hover on `{marker}` expected `{expected}`, got `{text}`"
        );
    }

    // 7. Signature help on incomplete calls
    for (source, marker, expected) in [
        (
            "use core::collections::HashMap; fn f(mut m: HashMap<i32, string>) { m.retain( }",
            "m.retain(",
            "FnMut",
        ),
        (
            "use core::collections::BTreeMap; fn f(mut m: BTreeMap<i32, i32>) { m.pop_first( }",
            "m.pop_first(",
            "pop_first",
        ),
        (
            "use core::collections::BinaryHeap; fn f(h: BinaryHeap<i32>) { h.peek( }",
            "h.peek(",
            "peek",
        ),
    ] {
        let sig_uri = "file:///collection-traits-sig.rils".to_owned();
        let sig_server = test_server(&sig_uri, source, HostContract::new());
        let offset = source.find(marker).unwrap() + marker.len();
        let [line, character] = position(source, offset);
        let help = sig_server
            .signature_help(&json!({
                "textDocument": { "uri": sig_uri },
                "position": { "line": line, "character": character }
            }))
            .unwrap();
        let label = help
            .pointer("/signatures/0/label")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert!(
            label.contains(expected),
            "signature help for `{marker}` expected `{expected}`, got `{help}`"
        );
    }
}
