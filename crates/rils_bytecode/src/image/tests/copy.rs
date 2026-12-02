use super::*;

#[test]
fn verifier_rejects_forged_copy_declarations_including_inactive_variants() {
    let source = include_str!("../../../tests/fixtures/copy/declarations.rils");
    for target in ["Text", "Mixed", "Missing"] {
        let mut module = compile(source).unwrap();
        let mut implementation = module
            .trait_implementations
            .iter()
            .find(|implementation| implementation.trait_name == "Copy")
            .unwrap()
            .clone();
        implementation.target = target.into();
        module.trait_implementations.push(implementation);
        let error = module.verify().unwrap_err();
        assert!(error.message.contains("Copy"), "{target}: {error}");
        assert!(module.to_bytes().is_err(), "{target}: export must verify");
        assert!(
            module.execute_value().is_err(),
            "{target}: execution must verify"
        );
    }
}

#[test]
fn verifier_rejects_invalid_concrete_key_trait_targets() {
    let source = include_str!("../../../tests/fixtures/hash_contracts/generic_derive.rils");
    for trait_name in ["Eq", "Hash"] {
        let mut module = compile(source).unwrap();
        let mut implementation = module
            .trait_implementations
            .iter()
            .find(|entry| entry.trait_name == trait_name && entry.target == "Key<i32>")
            .unwrap()
            .clone();
        implementation.target = "Key<i32, bool>".into();
        module.trait_implementations.push(implementation);
        let error = module.verify().unwrap_err();
        assert!(error.message.contains(trait_name), "{error}");
        assert!(module.to_bytes().is_err());
        assert!(module.execute_value().is_err());
    }
}

#[test]
fn verifier_rejects_invalid_generic_callback_entries() {
    let source = include_str!("../../../tests/fixtures/hash_contracts/callback_instances.rils");
    let module = compile(source).unwrap();
    let index = module
        .trait_implementations
        .iter()
        .position(|entry| !entry.generic_methods.is_empty())
        .unwrap();
    for kind in 0..5 {
        let mut forged = module.clone();
        if kind == 4 {
            let function = forged.trait_implementations[index].generic_methods[0].1;
            forged.functions[function].parameter_types[0] = Type::Bool;
            forged.functions[function].local_types[0] = Type::Bool;
            assert!(forged.verify().is_err(), "forged receiver");
            continue;
        }
        let entry = &mut forged.trait_implementations[index];
        match kind {
            0 => entry.generic_methods[0].1 = usize::MAX,
            1 => entry.generic_methods[0].0.clear(),
            2 => entry.generic_methods.push(entry.generic_methods[0].clone()),
            3 => {
                let (name, function) = entry.generic_methods[0].clone();
                entry.methods.insert(name, function);
            }
            _ => unreachable!(),
        }
        assert!(forged.verify().is_err(), "forged case {kind}");
        assert!(forged.to_bytes().is_err(), "forged case {kind}");
    }
}
