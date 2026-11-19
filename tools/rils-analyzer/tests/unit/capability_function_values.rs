use super::{
    FunctionSignature, HashMap, HostContract, Type, diagnostics, json, position, test_server,
};

#[test]
fn capability_function_values_keep_contextual_signatures_in_the_editor() {
    let text = include_str!("../fixtures/capability_function_values.rils");
    let uri = "file:///capability-function-values.rils".to_owned();
    let mut contract = HostContract::new();
    for (id, ty) in [(1, Type::I32), (2, Type::String)] {
        contract
            .register_function(
                id,
                "host::convert",
                FunctionSignature::fixed(vec![ty], Type::I32),
                "host::convert",
            )
            .unwrap();
    }
    let server = test_server(&uri, text, HashMap::new(), contract);
    let document = &server.documents[&uri];
    let errors = diagnostics(text, &document.analysis);
    assert!(errors.is_empty(), "{errors:?}");
    for (call, parameter) in [
        ("number(", "i32"),
        ("text(", "string"),
        ("emit(", "string"),
        ("query(", "string"),
    ] {
        let pos = position(text, text.find(call).unwrap() + call.len());
        let help = server.signature_help(&json!({"textDocument": {"uri": uri}, "position": {"line": pos[0], "character": pos[1]}})).unwrap();
        assert!(
            help["signatures"][0]["label"]
                .as_str()
                .is_some_and(|label| label.contains(parameter)),
            "{call}: {help}"
        );
    }
}
