use super::{HostContract, completion_named, json, position, test_server};

#[test]
fn trait_impl_targets_completion_and_signature_help_use_source_traits() {
    let text = include_str!("../fixtures/trait_impl_targets.rils");
    let uri = "file:///trait-impl-targets.rils";
    let server = test_server(uri, text, HostContract::new());
    for receiver in ["flag", "values"] {
        let start = text.find(&format!("{receiver}.inspect(")).unwrap();
        let pos = position(text, start + receiver.len() + 1);
        let completions = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let methods = completions
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| completion_named(item, "inspect"))
            .collect::<Vec<_>>();
        assert_eq!(methods.len(), 1, "{receiver}: {completions}");
        assert!(methods[0]["label"].as_str().unwrap().ends_with("-> i32"));
        let pos = position(text, start + receiver.len() + ".inspect(".len());
        let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        assert_eq!(
            help["signatures"][0]["label"], "fn inspect(i32) -> i32",
            "{receiver}: {help}"
        );
    }
}

#[test]
fn source_impl_completion_and_signature_help_keep_the_actual_receiver_type() {
    let text = include_str!("../fixtures/builtin_impls.rils");
    let analyzed = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let uri = "file:///builtin-impls.rils";
    let server = test_server(uri, text, HostContract::new());
    for (receiver, result) in [
        ("range", "Range<i16>"),
        ("declared", "Counter"),
        ("cursor", "Iter<i32>"),
    ] {
        let call = format!("{receiver}.into_iter(");
        let start = text.find(&call).unwrap();
        let pos = position(text, start + receiver.len() + 1);
        let completions = server
            .completion(&json!({
                "textDocument": {"uri": uri},
                "position": {"line": pos[0], "character": pos[1]},
            }))
            .unwrap();
        let methods = completions
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| completion_named(item, "into_iter"))
            .collect::<Vec<_>>();
        assert_eq!(methods.len(), 1, "{receiver}: {completions}");
        assert!(
            methods[0]["label"]
                .as_str()
                .unwrap()
                .ends_with(&format!("-> {result}")),
            "{receiver}: {}",
            methods[0]
        );

        let open = start + call.len() - 1;
        let pos = position(text, open + 1);
        let help = server
            .signature_help(&json!({
                "textDocument": {"uri": uri},
                "position": {"line": pos[0], "character": pos[1]},
            }))
            .unwrap();
        let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            signature.contains("into_iter()") && signature.ends_with(&format!("-> {result}")),
            "{receiver}: {help}"
        );
        let (_, resolved) = analyzed
            .typeck_results
            .resolved_call_containing(rils_frontend::SourceId::UNKNOWN, open)
            .expect("completion and signature help must share resolved call metadata");
        let rils_frontend::ResolvedCall::BuiltinImpl {
            implementation,
            target,
            method,
            ..
        } = resolved
        else {
            panic!("{receiver}: {resolved:?}");
        };
        assert_eq!(target.to_string(), result);
        assert_eq!(method, "into_iter");
        assert!(
            rils_builtins::BUILTIN_IMPLS
                .iter()
                .any(|declaration| declaration.id == implementation)
        );
    }

    let open = text.find("<Counter as Convert>::into_iter(").unwrap()
        + "<Counter as Convert>::into_iter(".len();
    let pos = position(text, open);
    let help = server
        .signature_help(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": pos[0], "character": pos[1]},
        }))
        .unwrap();
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.ends_with("-> Counter")),
        "{help}"
    );
}

#[test]
fn source_impl_completion_does_not_follow_a_user_trait_with_the_same_name() {
    let text = include_str!("../fixtures/builtin_impls.rils");
    let uri = "file:///builtin-impl-identity.rils";
    let server = test_server(uri, text, HostContract::new());
    let pos = position(text, text.find("fake.next(").unwrap() + "fake.".len());
    let completions = server
        .completion(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": pos[0], "character": pos[1]},
        }))
        .unwrap();
    let items = completions.as_array().unwrap();
    assert!(
        items.iter().any(|item| completion_named(item, "next")),
        "{completions}"
    );
    assert!(
        !items.iter().any(|item| completion_named(item, "into_iter")),
        "{completions}"
    );
}

#[test]
fn convert_and_collect_completions_and_signature_help_work() {
    let text = r#"
fn run() {
    let a = Vec::from([1, 2]);
    let b = Vec::from_iter(0..3);
    let mut s = string::from("hi");
    s.extend(['!']);
    let c = (0..3).collect::<Vec<i32>>();
    let d: i64 = 1i32.into();
    let e: Result<i16, TryFromIntError> = 2i64.try_into();
    let _ = (a, b, s, c, d, e);
}
"#;
    let uri = "file:///convert-and-collect.rils";
    let server = test_server(uri, text, HostContract::new());

    // Vec::from and Vec::from_iter associated completions
    let vec_pos = position(text, text.find("Vec::from(").unwrap() + "Vec::".len());
    let vec_completions = server
        .completion(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": vec_pos[0], "character": vec_pos[1]},
        }))
        .unwrap();
    let vec_items = vec_completions.as_array().unwrap();
    assert!(
        vec_items.iter().any(|item| completion_named(item, "from")),
        "expected Vec::from completion: {vec_completions}"
    );
    assert!(
        vec_items
            .iter()
            .any(|item| completion_named(item, "from_iter")),
        "expected Vec::from_iter completion: {vec_completions}"
    );

    // string::from associated completion and s.extend member completion
    let str_pos = position(text, text.find("string::from(").unwrap() + "string::".len());
    let str_completions = server
        .completion(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": str_pos[0], "character": str_pos[1]},
        }))
        .unwrap();
    assert!(
        str_completions
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "from")),
        "expected string::from completion: {str_completions}"
    );

    let extend_pos = position(text, text.find("s.extend(").unwrap() + "s.".len());
    let extend_completions = server
        .completion(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": extend_pos[0], "character": extend_pos[1]},
        }))
        .unwrap();
    let extend_items = extend_completions.as_array().unwrap();
    assert!(
        extend_items
            .iter()
            .any(|item| completion_named(item, "extend")),
        "expected s.extend completion: {extend_completions}"
    );
    assert!(
        extend_items
            .iter()
            .any(|item| completion_named(item, "into")),
        "expected s.into completion: {extend_completions}"
    );

    // (0..3).collect member completion
    let collect_pos = position(text, text.find(".collect::<").unwrap() + 1);
    let collect_completions = server
        .completion(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": collect_pos[0], "character": collect_pos[1]},
        }))
        .unwrap();
    assert!(
        collect_completions
            .as_array()
            .unwrap()
            .iter()
            .any(|item| completion_named(item, "collect")),
        "expected Range::collect completion: {collect_completions}"
    );

    // Signature help on Vec::from([1, 2])
    let from_open = text.find("Vec::from(").unwrap() + "Vec::from(".len();
    let from_pos = position(text, from_open);
    let help = server
        .signature_help(&json!({
            "textDocument": {"uri": uri},
            "position": {"line": from_pos[0], "character": from_pos[1]},
        }))
        .unwrap();
    assert!(
        help["signatures"][0]["label"]
            .as_str()
            .is_some_and(|label| label.contains("from(")),
        "expected Vec::from signature help: {help}"
    );
}
