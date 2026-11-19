use rils_bytecode::{BytecodeModule, compile};
use rils_runtime::Engine;

#[test]
fn generic_type_defaults_retain_cross_file_definitions() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/generic_type_defaults/project/main.rils");
    assert_eq!(
        Engine::new()
            .eval_file_value(&entry)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        assert_eq!(
            image.execute_value().unwrap().get_cloned::<bool>(),
            Ok(true)
        );
    }
}

#[test]
fn generic_type_defaults_match_inference_in_both_backends() {
    for source in [
        include_str!("fixtures/generic_type_defaults/values.rils"),
        include_str!("fixtures/generic_type_defaults/factories.rils"),
    ] {
        assert_eq!(
            Engine::new()
                .eval_value(source)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for image in [&module, &loaded] {
            assert_eq!(
                image.execute_value().unwrap().get_cloned::<bool>(),
                Ok(true)
            );
        }
    }
}

#[test]
fn generic_type_defaults_reject_invalid_unused_defaults_before_execution() {
    let source = include_str!("fixtures/generic_type_defaults/invalid.rils");
    for error in [
        Engine::new().eval_value(source).unwrap_err().to_string(),
        compile(source).err().expect("invalid default").to_string(),
    ] {
        assert!(
            error.contains("does not implement required trait `Mark`"),
            "{error}"
        );
    }
}
