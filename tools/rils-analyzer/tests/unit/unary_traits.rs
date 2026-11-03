use super::{HashMap, HostContract, completion_named, json, position, test_server};

#[test]
fn unary_members_follow_declared_instance_ranges_and_concrete_signatures() {
    let text = include_str!("../fixtures/unary_traits.rils");
    let analyzed = rils_frontend::analysis::analyze(text).unwrap();
    assert!(
        analyzed.diagnostics.is_empty(),
        "{:?}",
        analyzed.diagnostics
    );
    let uri = "file:///unary-traits.rils".to_owned();
    let server = test_server(&uri, text, HashMap::new(), HostContract::new());
    for (call, ty, absent) in [
        ("signed.neg(", "i16", None),
        ("unsigned.not(", "u16", Some("neg")),
        ("flag.not(", "bool", Some("neg")),
        ("real.neg(", "f32", Some("not")),
    ] {
        let start = text.find(call).unwrap();
        let receiver = call.find('.').unwrap() + 1;
        let pos = position(text, start + receiver);
        let items = server.completion(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let method = &call[receiver..call.len() - 1];
        let items = items.as_array().unwrap();
        assert!(
            items.iter().any(|item| completion_named(item, method)),
            "{items:?}"
        );
        if let Some(absent) = absent {
            assert!(
                !items.iter().any(|item| completion_named(item, absent)),
                "{items:?}"
            );
        }
        let pos = position(text, start + call.len());
        let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        let signature = help["signatures"][0]["label"].as_str().unwrap_or_default();
        assert!(
            signature.contains(method) && signature.contains(ty),
            "{help}"
        );
    }
    let pos = position(text, text.rfind("result").unwrap());
    let hover = server.hover(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
    assert!(hover.to_string().contains("i32"), "{hover}");
}
