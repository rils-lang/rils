use std::{cell::RefCell, rc::Rc};

use rils_bytecode::{BytecodeHost, BytecodeModule, HostContract, compile, compile_with_host};
use rils_execution::{FunctionSignature, Type, Value, value::native_i32};
use rils_runtime::Engine;

#[test]
fn filesystem_function_values_keep_capability_imports_in_all_backends() {
    let source = include_str!("fixtures/capability_function_values/filesystem.rils");
    assert_eq!(
        rils_runtime::eval_value(source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    for image in [&module, &loaded] {
        for name in ["std::fs::read_to_string", "std::fs::try_exists"] {
            assert!(
                image
                    .imports()
                    .iter()
                    .any(|import| import.name == name && import.capability == "std::fs")
            );
        }
        assert!(
            image
                .execute_value_with_host(&BytecodeHost::standard())
                .is_err()
        );
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
    }
}

#[test]
fn variadic_imports_use_contextual_function_signatures_and_output_policy() {
    let source = include_str!("fixtures/capability_function_values/output.rils");
    let output = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Engine::new();
    let captured = output.clone();
    engine.set_output_handler(move |text, newline| {
        captured.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    });
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    let expected = output.take();
    assert_eq!(
        expected,
        vec![
            ("hello".into(), false),
            ("value:42".into(), true),
            ("done".into(), true)
        ]
    );
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    let captured = output.clone();
    host.set_output_handler(move |text, newline| {
        captured.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    })
    .unwrap();
    for image in [&module, &loaded] {
        assert!(
            image
                .execute_value_with_host(&BytecodeHost::standard())
                .is_err()
        );
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
        assert_eq!(output.take(), expected);
    }
}

fn increment(arguments: &[Value]) -> Result<Value, String> {
    Ok(native_i32(arguments[0].get_cloned::<i32>()? + 1).into())
}

#[test]
fn host_function_values_preserve_aliases_callbacks_and_authorization() {
    let source = include_str!("fixtures/capability_function_values/host.rils");
    let signature = FunctionSignature::fixed(vec![Type::I32], Type::I32);
    let mut contract = HostContract::new();
    contract
        .register_function(1, "host::increment", signature.clone(), "host::numbers")
        .unwrap();
    let mut engine = Engine::new();
    engine
        .register_module_typed_function("host", "increment", vec![Type::I32], Type::I32, increment)
        .unwrap();
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<i32>(),
        Ok(42)
    );
    let module = compile_with_host(source, &contract).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.register_function("host::increment", signature, "host::numbers", increment)
        .unwrap();
    for image in [&module, &loaded] {
        assert!(
            image
                .execute_value_with_host(&host)
                .unwrap_err()
                .message
                .contains("not authorized")
        );
    }
    host.allow_capability("host::numbers");
    for image in [&module, &loaded] {
        assert_eq!(
            image
                .imports()
                .iter()
                .filter(|import| import.name == "host::increment")
                .count(),
            1
        );
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(42)
        );
    }
}

fn overload_contract() -> HostContract {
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
    contract
}

#[test]
fn host_overload_function_values_select_exact_contextual_signatures() {
    let source = include_str!("fixtures/capability_function_values/overloads.rils");
    let module = compile_with_host(source, &overload_contract()).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.allow_capability("host::convert");
    host.register_function(
        "host::convert",
        FunctionSignature::fixed(vec![Type::I32], Type::I32),
        "host::convert",
        increment,
    )
    .unwrap();
    host.register_function(
        "host::convert",
        FunctionSignature::fixed(vec![Type::String], Type::I32),
        "host::convert",
        |_| Ok(native_i32(21).into()),
    )
    .unwrap();
    for image in [&module, &loaded] {
        assert_eq!(
            image
                .imports()
                .iter()
                .filter(|import| import.name == "host::convert")
                .count(),
            2
        );
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(42)
        );
    }
}

#[test]
fn import_value_diagnostics_identify_ambiguous_or_unresolved_paths() {
    for (source, expected) in [
        (
            include_str!("fixtures/capability_function_values/ambiguous.rils"),
            "ambiguous",
        ),
        (
            include_str!("fixtures/capability_function_values/wrong_overload.rils"),
            "no matching",
        ),
    ] {
        let error = compile_with_host(source, &overload_contract())
            .err()
            .expect("invalid overload value");
        assert!(error.message.contains(expected), "{error}");
        assert_eq!(&source[error.span.start..error.span.end], "host::convert");
    }
    let source = include_str!("fixtures/capability_function_values/unknown_variadic.rils");
    let error = compile(source)
        .err()
        .expect("variadic value needs a fixed signature");
    assert!(error.message.contains("fixed signature"), "{error}");
    assert_eq!(&source[error.span.start..error.span.end], "std::io::print");
}

#[test]
fn imported_function_values_keep_canonical_identity_across_files() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/capability_function_values/project/main.rils");
    assert_eq!(
        Engine::new()
            .eval_file_value(&entry)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    host.enable_standard_fs().unwrap();
    for image in [&module, &loaded] {
        let imports = image
            .imports()
            .iter()
            .filter(|import| import.name == "std::fs::try_exists")
            .collect::<Vec<_>>();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0].capability, "std::fs");
        assert_eq!(
            image
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
    }
}

#[test]
fn function_value_linking_rejects_signature_and_capability_mismatches() {
    let source = include_str!("fixtures/capability_function_values/host.rils");
    let signature = FunctionSignature::fixed(vec![Type::I32], Type::I32);
    let mut contract = HostContract::new();
    contract
        .register_function(1, "host::increment", signature.clone(), "host::numbers")
        .unwrap();
    let module = compile_with_host(source, &contract).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for (binding_signature, capability, message) in [
        (
            FunctionSignature::fixed(vec![Type::String], Type::I32),
            "host::numbers",
            "signature mismatch",
        ),
        (signature, "host::other", "capability mismatch"),
    ] {
        let mut host = BytecodeHost::standard();
        host.allow_capability("host::numbers");
        host.allow_capability("host::other");
        host.register_function("host::increment", binding_signature, capability, |_| {
            panic!("a mismatched import must not execute")
        })
        .unwrap();
        for image in [&module, &loaded] {
            assert!(
                image
                    .execute_value_with_host(&host)
                    .unwrap_err()
                    .message
                    .contains(message)
            );
        }
    }
}
