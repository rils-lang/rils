use super::{
    CompilationSession, Connection, HashMap, HashSet, HostContexts, HostContract, Server,
    completion_named, json, position, test_server,
};

fn dot_completions(source: &str, marker: &str) -> Vec<serde_json::Value> {
    let uri = "file:///option-result-completion.rils".to_owned();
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
fn option_and_result_helper_methods_surface_in_completion_hover_and_signature_help() {
    // 1. Plain Option<i32> completion includes general helpers & excludes specialized ones.
    let opt_i32_items = dot_completions("fn f(o: Option<i32>) { o. }", "o.");
    for expected in [
        "as_ref",
        "as_mut",
        "unwrap_or_else",
        "unwrap_or_default",
        "map_or",
        "map_or_else",
        "ok_or",
        "ok_or_else",
        "zip",
        "is_some_and",
        "expect",
    ] {
        assert!(
            opt_i32_items
                .iter()
                .any(|item| completion_named(item, expected)),
            "missing `Option<i32>.{expected}` in {opt_i32_items:?}"
        );
    }
    for excluded in ["copied", "cloned", "flatten", "transpose"] {
        assert!(
            !opt_i32_items
                .iter()
                .any(|item| completion_named(item, excluded)),
            "unexpected `Option<i32>.{excluded}` in {opt_i32_items:?}"
        );
    }

    // 2. Specialized receivers surface copied/cloned/flatten/transpose with trait-bound filtering.
    let opt_ref_i32 = dot_completions("fn f(o: Option<&i32>) { o. }", "o.");
    assert!(
        opt_ref_i32
            .iter()
            .any(|item| completion_named(item, "copied"))
    );
    assert!(
        opt_ref_i32
            .iter()
            .any(|item| completion_named(item, "cloned"))
    );

    let opt_ref_nocopy = dot_completions(
        "struct NoCopy { s: string } fn f(o: Option<&NoCopy>) { o. }",
        "o.",
    );
    assert!(
        !opt_ref_nocopy
            .iter()
            .any(|item| completion_named(item, "copied")),
        "Option<&NoCopy> should not offer `copied`: {opt_ref_nocopy:?}"
    );
    assert!(
        !opt_ref_nocopy
            .iter()
            .any(|item| completion_named(item, "cloned")),
        "Option<&NoCopy> should not offer `cloned`: {opt_ref_nocopy:?}"
    );

    let opt_opt = dot_completions("fn f(o: Option<Option<i32>>) { o. }", "o.");
    assert!(opt_opt.iter().any(|item| completion_named(item, "flatten")));

    let opt_res = dot_completions("fn f(o: Option<Result<i32, string>>) { o. }", "o.");
    assert!(
        opt_res
            .iter()
            .any(|item| completion_named(item, "transpose"))
    );

    let res_ref_str = dot_completions("fn f(r: Result<&string, i32>) { r. }", "r.");
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "cloned"))
    );
    assert!(
        !res_ref_str
            .iter()
            .any(|item| completion_named(item, "copied"))
    );
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "is_ok_and"))
    );
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "is_err_and"))
    );
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "unwrap_or_else"))
    );
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "map_or"))
    );
    assert!(
        res_ref_str
            .iter()
            .any(|item| completion_named(item, "map_or_else"))
    );

    let res_opt = dot_completions("fn f(r: Result<Option<i32>, string>) { r. }", "r.");
    assert!(
        res_opt
            .iter()
            .any(|item| completion_named(item, "transpose"))
    );

    // 3. `Option::` and `Result::` path completions include inherent source impl methods.
    let opt_path = dot_completions("fn f() { let _ = Option:: }", "Option::");
    for expected in [
        "as_ref",
        "as_mut",
        "copied",
        "cloned",
        "flatten",
        "transpose",
        "zip",
        "expect",
    ] {
        assert!(
            opt_path.iter().any(|item| completion_named(item, expected)),
            "missing `Option::{expected}` in {opt_path:?}"
        );
    }
    let res_path = dot_completions("fn f() { let _ = Result:: }", "Result::");
    for expected in [
        "as_ref",
        "as_mut",
        "copied",
        "cloned",
        "flatten",
        "transpose",
        "expect_err",
    ] {
        assert!(
            res_path.iter().any(|item| completion_named(item, expected)),
            "missing `Result::{expected}` in {res_path:?}"
        );
    }

    // 4. Hover & signature help on inherent source impl (`as_ref`, `copied`) and `&str` `expect`.
    let source = r#"
fn probe(o: Option<i32>) {
    let r = o.as_ref();
    let c = r.copied();
    let v = c.expect("missing");
    let _ = v;
}
"#;
    let uri = "file:///option-result-hover-sig.rils".to_owned();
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
    server.update_document(uri.clone(), source.into()).unwrap();

    let as_ref_pos = position(source, source.find("as_ref").unwrap() + 2);
    let as_ref_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": as_ref_pos[0], "character": as_ref_pos[1] }
        }))
        .unwrap();
    let as_ref_text = as_ref_hover["contents"]["value"].as_str().unwrap();
    assert!(
        as_ref_text.contains("as_ref") && as_ref_text.contains("Option<&T>"),
        "unexpected hover for `as_ref`: {as_ref_text}"
    );

    let copied_pos = position(source, source.find("copied").unwrap() + 2);
    let copied_hover = server
        .hover(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": copied_pos[0], "character": copied_pos[1] }
        }))
        .unwrap();
    let copied_text = copied_hover["contents"]["value"].as_str().unwrap();
    assert!(
        copied_text.contains("copied") && copied_text.contains("Copy"),
        "unexpected hover for `copied`: {copied_text}"
    );

    let expect_sig_pos = position(
        source,
        source.find(r#"expect("missing")"#).unwrap() + "expect(".len(),
    );
    let expect_sig = server
        .signature_help(&json!({
            "textDocument": { "uri": uri },
            "position": { "line": expect_sig_pos[0], "character": expect_sig_pos[1] }
        }))
        .unwrap();
    let expect_label = expect_sig["signatures"][0]["label"].as_str().unwrap();
    assert!(
        expect_label.contains("&str"),
        "expected `&str` in `expect` signature help, got {expect_label}"
    );
}
