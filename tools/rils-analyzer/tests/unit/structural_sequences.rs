use super::{HostContract, completion_named, json, position, test_server};

#[test]
fn structural_sequence_completion_uses_declared_receivers() {
    let text = include_str!("../fixtures/structural_sequences.rils");
    let analysis = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let uri = "file:///structural-sequences.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());
    for (receiver, owned) in [("values", false), ("array", true), ("borrowed", false)] {
        let offset = text.find(&format!("{receiver}.len(")).unwrap() + receiver.len() + 1;
        let pos = position(text, offset);
        let result = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let items = result.as_array().unwrap();
        for name in ["len", "iter", "contains", "is_empty"] {
            assert!(
                items.iter().any(|item| completion_named(item, name)),
                "{receiver}: {result}"
            );
        }
        for name in ["push", "clear", "truncate"] {
            assert!(
                !items.iter().any(|item| completion_named(item, name)),
                "{receiver}: {result}"
            );
        }
        assert_eq!(
            items.iter().any(|item| completion_named(item, "into_iter")),
            owned,
            "{receiver}: {result}"
        );
    }
}

#[test]
fn collection_borrowed_iter_and_iter_mut_completion_visibility() {
    let text = include_str!("../fixtures/collection_iter_mut.rils");
    let analysis = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let uri = "file:///collection-iter-mut.rils".to_owned();
    let server = test_server(&uri, text, HostContract::new());

    for (needle, receiver, expect_iter, expect_iter_mut) in [
        ("vec.iter_mut()", "vec", true, true),
        ("deque.iter()", "deque", true, true),
        ("heap.iter()", "heap", true, false),
        ("map.iter_mut()", "map", true, true),
        ("bmap.iter_mut()", "bmap", true, true),
        ("hset.iter()", "hset", true, false),
        ("bset.iter()", "bset", true, false),
        ("arr.iter_mut()", "arr", true, true),
        ("slice_mut.iter_mut()", "slice_mut", true, true),
    ] {
        let offset = text.find(needle).unwrap() + receiver.len() + 1;
        let pos = position(text, offset);
        let result = server
            .completion(&json!({
                "textDocument": { "uri": uri },
                "position": { "line": pos[0], "character": pos[1] }
            }))
            .unwrap();
        let items = result.as_array().unwrap();
        assert_eq!(
            items.iter().any(|item| completion_named(item, "iter")),
            expect_iter,
            "{receiver}: {result}"
        );
        assert_eq!(
            items.iter().any(|item| completion_named(item, "iter_mut")),
            expect_iter_mut,
            "{receiver}: {result}"
        );
    }
}
