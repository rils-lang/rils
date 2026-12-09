use super::{
    CompilationSession, Connection, HashMap, HashSet, HostContexts, HostContract, Server,
    completion_named, json, position, test_server,
};

fn dot_completions(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///vec-array-slice-completion.rils".to_owned();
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
fn vec_array_and_slice_methods_surface_in_completion_hover_and_signature_help() {
    // 1. Vec<i32> dot completion includes native capacity/swap + general source impls, excludes join.
    let vec_i32 = dot_completions("fn f(mut v: Vec<i32>) { v. }", "v.");
    for expected in [
        "capacity",
        "reserve",
        "swap",
        "as_slice",
        "as_mut_slice",
        "get",
        "get_mut",
        "first",
        "first_mut",
        "last",
        "last_mut",
        "reverse",
        "sort",
        "sort_by",
        "retain",
        "dedup",
        "resize",
        "clone",
    ] {
        assert!(
            vec_i32.iter().any(|item| completion_named(item, expected)),
            "missing `Vec<i32>.{expected}` in {vec_i32:?}"
        );
    }
    assert!(
        !vec_i32.iter().any(|item| completion_named(item, "join")),
        "Vec<i32> should not offer `join`: {vec_i32:?}"
    );

    // 2. Vec<string> and Vec<&str> offer `join`; Vec<NoOrd> omits `sort`/`dedup`/`resize`.
    for (ty, source) in [
        ("Vec<string>", "fn f(v: Vec<string>) { v. }"),
        ("Vec<&str>", "fn f(v: Vec<&str>) { v. }"),
    ] {
        let items = dot_completions(source, "v.");
        assert!(
            items.iter().any(|item| completion_named(item, "join")),
            "missing `{ty}.join` in {items:?}"
        );
    }

    let vec_plain = dot_completions(
        "struct Plain { x: i32 } fn f(mut v: Vec<Plain>) { v. }",
        "v.",
    );
    for expected in [
        "get", "first", "last", "as_slice", "reverse", "retain", "sort_by", "swap",
    ] {
        assert!(
            vec_plain
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `Vec<Plain>.{expected}`"
        );
    }
    for excluded in ["sort", "dedup", "resize", "join"] {
        assert!(
            !vec_plain
                .iter()
                .any(|item| completion_named(item, excluded)),
            "Vec<Plain> should not offer `{excluded}`: {vec_plain:?}"
        );
    }

    // 3. Array [T; N] and slice &[T] dot completion + generic T: Clone filtering
    let arr_i32 = dot_completions("fn f(mut a: [i32; 3]) { a. }", "a.");
    for expected in [
        "as_slice",
        "as_mut_slice",
        "get",
        "get_mut",
        "first",
        "first_mut",
        "last",
        "last_mut",
        "to_vec",
    ] {
        assert!(
            arr_i32.iter().any(|item| completion_named(item, expected)),
            "missing `[i32; 3].{expected}`"
        );
    }
    let arr_noclone = dot_completions(
        "struct NoClone { x: i32 } fn f(a: [NoClone; 2]) { a. }",
        "a.",
    );
    assert!(
        arr_noclone
            .iter()
            .any(|item| completion_named(item, "as_slice"))
    );
    assert!(
        !arr_noclone
            .iter()
            .any(|item| completion_named(item, "to_vec"))
    );

    let slice_str = dot_completions("fn f(s: &[&str]) { s. }", "s.");
    for expected in ["get", "first", "last", "to_vec", "join"] {
        assert!(
            slice_str
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `&[&str].{expected}`"
        );
    }

    let generic_clone_slice = dot_completions("fn f<T: Clone>(s: &[T]) { s. }", "s.");
    assert!(
        generic_clone_slice
            .iter()
            .any(|item| completion_named(item, "to_vec")),
        "missing generic `&[T: Clone].to_vec`: {generic_clone_slice:?}"
    );
    assert!(
        generic_clone_slice
            .iter()
            .any(|item| completion_named(item, "first")),
        "missing generic `&[T: Clone].first`"
    );
    let generic_unbounded_slice = dot_completions("fn f<T>(s: &[T]) { s. }", "s.");
    assert!(
        generic_unbounded_slice
            .iter()
            .any(|item| completion_named(item, "first"))
    );
    assert!(
        !generic_unbounded_slice
            .iter()
            .any(|item| completion_named(item, "to_vec")),
        "unbounded `&[T]` should not offer `to_vec`"
    );

    // 4. Vec:: associated path completion
    let vec_path = dot_completions("fn f() { Vec:: }", "Vec::");
    for expected in [
        "new",
        "with_capacity",
        "capacity",
        "reserve",
        "swap",
        "as_slice",
        "get",
        "sort",
        "join",
    ] {
        assert!(
            vec_path.iter().any(|item| completion_named(item, expected)),
            "missing `Vec::{expected}` in {vec_path:?}"
        );
    }

    // 5. Hover on inherent #[rils_source_impl] methods on Vec, array, and slice
    let hover_source = r#"
        fn cmp_i32(x: &i32, y: &i32) -> core::cmp::Ordering {
            x.cmp(y)
        }
        fn demo(mut v: Vec<i32>, a: [i32; 2]) {
            let s = v.as_slice();
            let _ = s.to_vec();
            let _ = a.first();
            v.sort_by(cmp_i32);
        }
    "#;
    let uri = "file:///vec-array-slice-hover.rils".to_owned();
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
        ("v.as_slice", "fn as_slice"),
        ("s.to_vec", "fn to_vec"),
        ("a.first", "fn first"),
        ("v.sort_by", "fn sort_by"),
    ] {
        let offset = hover_source.find(marker).unwrap() + 2;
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

    // 6. Signature help on incomplete calls for #[rils_source_impl] and native methods
    for (source, marker, expected) in [
        ("fn f(mut v: Vec<i32>) { v.resize( }", "v.resize(", "usize"),
        ("fn f(v: Vec<string>) { v.join( }", "v.join(", "&str"),
        ("fn f(s: &[i32]) { s.get( }", "s.get(", "usize"),
        ("fn f(mut v: Vec<i32>) { v.swap( }", "v.swap(", "usize"),
    ] {
        let sig_uri = "file:///vec-array-slice-sig.rils".to_owned();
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
