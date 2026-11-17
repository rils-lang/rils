use super::{HostContract, completion_named, json, position, test_server};
use std::collections::HashMap;

#[test]
fn trait_impl_targets_completion_and_signature_help_use_source_traits() {
    let text = include_str!("../fixtures/trait_impl_targets.rils");
    let uri = "file:///trait-impl-targets.rils";
    let server = test_server(uri, text, HashMap::new(), HostContract::new());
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
    let server = test_server(uri, text, HashMap::new(), HostContract::new());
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
    let server = test_server(uri, text, HashMap::new(), HostContract::new());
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
