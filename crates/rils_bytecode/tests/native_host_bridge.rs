use rils_bytecode::{BytecodeHost, BytecodeModule, compile};

#[test]
fn filesystem_bridge_preserves_results_errors_paths_and_capability_imports() {
    let root = std::env::temp_dir().join(format!("rils-native-host-bridge-{}", std::process::id()));
    let source = include_str!("fixtures/native_host_bridge/filesystem.rils")
        .replace("__ROOT__", &root.to_str().unwrap().replace('\\', "/"));
    let module = compile(&source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    for image in [&module, &loaded] {
        assert!(
            image
                .imports()
                .iter()
                .any(|import| import.name == "std::fs::read_dir" && import.capability == "std::fs")
        );
        assert!(
            image
                .execute_value_with_host(&BytecodeHost::standard())
                .is_err()
        );
    }
    for (backend, result) in [
        (
            "interpreter",
            rils_runtime::eval_value(&source).map_err(|error| error.to_string()),
        ),
        (
            "VM",
            module
                .execute_value_with_host(&host)
                .map_err(|error| error.to_string()),
        ),
        (
            "loaded VM",
            loaded
                .execute_value_with_host(&host)
                .map_err(|error| error.to_string()),
        ),
    ] {
        assert_eq!(
            result
                .unwrap_or_else(|error| panic!("{backend}: {error}"))
                .get_cloned::<i32>(),
            Ok(42)
        );
    }
    assert!(!root.exists());
}
