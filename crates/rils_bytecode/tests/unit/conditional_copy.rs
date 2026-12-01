use super::*;

#[test]
fn verifier_checks_concrete_copy_targets_and_rejects_unbounded_type_syntax() {
    let source = include_str!("../fixtures/generic_bindings/copy_policy.rils");
    let original = compile(source).unwrap();
    for target in [
        "Choice<string>".to_owned(),
        "Token<i32, bool>".to_owned(),
        "Unknown<i32>".to_owned(),
        "Token<_>".to_owned(),
        "Token<i32>; fn injected() {}".to_owned(),
        format!("Token<{}i32{}>", "Option<".repeat(100), ">".repeat(100)),
        format!("Token<{}i32>", "fn() -> ".repeat(100)),
        format!("Token<{}i32>", "&".repeat(100)),
    ] {
        let mut module = original.clone();
        let mut entry = module
            .trait_implementations
            .iter()
            .find(|entry| entry.trait_name == "Copy")
            .unwrap()
            .clone();
        entry.target = target.clone();
        module.trait_implementations.push(entry);
        let error = module.verify().expect_err(&target);
        assert!(error.message.contains("Copy"), "{target}: {error}");
        assert!(module.to_bytes().is_err(), "{target}");
        assert!(module.execute_value().is_err(), "{target}");
    }
}

#[test]
fn removed_instance_marker_cannot_survive_in_mutable_runtime_flags() {
    let source = include_str!("../fixtures/generic_bindings/copy_policy.rils");
    let mut module = compile(source).unwrap();
    assert!(module.call_value("number", vec![]).unwrap().is_copy());
    module
        .trait_implementations
        .retain(|entry| entry.trait_name != "Copy");
    assert!(!module.call_value("number", vec![]).unwrap().is_copy());
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    assert!(!loaded.call_value("number", vec![]).unwrap().is_copy());
}
