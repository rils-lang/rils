use rils_bytecode::{BytecodeHost, BytecodeModule, HostContract, compile, compile_with_host};
use rils_execution::{FunctionSignature, Type, Value, value::native_i32};
use rils_runtime::Engine;

fn increment(arguments: &[Value]) -> Result<Value, String> {
    Ok(native_i32(arguments[0].get_cloned::<i32>()? + 1).into())
}

fn hosts() -> (HostContract, Engine, BytecodeHost) {
    let signature = FunctionSignature::fixed(vec![Type::I32], Type::I32);
    let mut contract = HostContract::new();
    contract
        .register_function(1, "host::increment", signature.clone(), "host::numbers")
        .unwrap();
    let mut engine = Engine::new();
    engine
        .register_module_typed_function("host", "increment", vec![Type::I32], Type::I32, increment)
        .unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    host.register_function("host::increment", signature, "host::numbers", increment)
        .unwrap();
    host.allow_capability("host::numbers");
    (contract, engine, host)
}

fn check(module: BytecodeModule, host: &BytecodeHost) {
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        assert!(
            image
                .execute_value_with_host(&BytecodeHost::standard())
                .is_err()
        );
        assert_eq!(
            image
                .execute_value_with_host(host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
        assert!(image.imports().iter().all(|import| matches!(
            import.name.as_str(),
            "std::fs::try_exists" | "host::increment"
        )));
    }
}

#[test]
fn external_function_exports_keep_identity_across_files_and_globs() {
    let (contract, mut engine, host) = hosts();
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/external_function_exports/project/main.rils");
    assert_eq!(
        engine.eval_file_value(&entry).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    check(
        rils_bytecode::compile_file_with_host(&entry, &contract).unwrap(),
        &host,
    );
}

#[test]
fn external_functions_are_visible_before_their_module_imports() {
    let (contract, mut engine, host) = hosts();
    let source = include_str!("fixtures/external_function_exports/forward.rils");
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    check(compile_with_host(source, &contract).unwrap(), &host);
}

#[test]
fn external_function_exports_follow_module_and_member_aliases() {
    let (contract, mut engine, host) = hosts();
    let source = include_str!("fixtures/external_function_exports/aliases.rils");
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    check(compile_with_host(source, &contract).unwrap(), &host);
}

#[test]
fn external_function_exports_preserve_host_overload_sets() {
    let mut contract = HostContract::new();
    let mut host = BytecodeHost::standard();
    for (id, ty) in [(1, Type::I32), (2, Type::String)] {
        let signature = FunctionSignature::fixed(vec![ty], Type::I32);
        contract
            .register_function(id, "host::convert", signature.clone(), "host::convert")
            .unwrap();
        host.register_function(
            "host::convert",
            signature,
            "host::convert",
            move |arguments| {
                Ok(native_i32(if id == 1 {
                    arguments[0].get_cloned::<i32>()? + 1
                } else {
                    4
                })
                .into())
            },
        )
        .unwrap();
    }
    host.allow_capability("host::convert");
    let source = include_str!("fixtures/external_function_exports/overloads.rils");
    let module = compile_with_host(source, &contract).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        assert_eq!(image.imports().len(), 2);
        assert!(
            image
                .imports()
                .iter()
                .all(|import| import.name == "host::convert")
        );
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(46)
        );
    }
}

#[test]
fn external_function_exports_reject_private_cyclic_and_ambiguous_names() {
    for (source, expected) in [
        (
            include_str!("fixtures/external_function_exports/private.rils"),
            "cannot resolve public re-export",
        ),
        (
            include_str!("fixtures/external_function_exports/cyclic.rils"),
            "cannot resolve public re-export",
        ),
        (
            include_str!("fixtures/external_function_exports/ambiguous.rils"),
            "ambiguous public re-export",
        ),
    ] {
        let error = compile(source).err().expect("invalid re-export must fail");
        assert!(error.message.contains(expected), "{error}");
        assert!(error.span.end > error.span.start);
    }
}

#[test]
fn external_function_exports_allow_repeated_paths_to_the_same_declaration() {
    let source = include_str!("fixtures/external_function_exports/duplicate.rils");
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    assert_eq!(
        Engine::new()
            .eval_value(source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    check(compile(source).unwrap(), &host);
}

#[test]
fn external_function_exports_keep_native_generic_callback_contracts() {
    let source = include_str!("fixtures/external_function_exports/native.rils");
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

#[test]
fn external_function_exports_report_the_actual_dependency_location() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/external_function_exports/missing/main.rils");
    let error = rils_bytecode::compile_file_with_host(&entry, &hosts().0)
        .err()
        .expect("missing export");
    assert!(error.message.contains("host::missing"), "{error}");
    assert!(
        error
            .source_name()
            .is_some_and(|name| name.ends_with("api.rils")),
        "{error:?}"
    );
    let source = error.source_text().unwrap();
    assert!(source[error.span.start..error.span.end].contains("host::missing"));
}

#[test]
fn external_function_exports_cannot_access_private_aliases() {
    for source in [
        include_str!("fixtures/external_function_exports/private_call.rils"),
        include_str!("fixtures/external_function_exports/private_import.rils"),
        include_str!("fixtures/external_function_exports/private_value.rils"),
    ] {
        let error = compile(source).err().expect("private alias");
        assert!(error.message.contains("private"), "{error}");
        assert!(Engine::new().eval_value(source).is_err());
    }
}
