use rils_bytecode::{BytecodeHost, BytecodeModule, compile};
use std::{cell::RefCell, rc::Rc};

#[test]
fn removed_stdlib_functions_are_unavailable_even_through_legacy_module_paths() {
    for source in include_str!("fixtures/builtin_entries/removed_functions.rils").lines() {
        assert!(compile(source).is_err(), "{source}");
        assert!(rils_runtime::eval_value(source).is_err(), "{source}");
    }
}

#[test]
fn an_explicit_host_binding_keeps_its_original_argument_frame() {
    let module = compile(include_str!("fixtures/builtin_entries/override.rils")).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let calls = Rc::new(RefCell::new(0));
    let recorded = calls.clone();
    let mut host = BytecodeHost::standard();
    host.allow_capability("std::io");
    host.register_function(
        "std::io::println",
        rils_frontend::FunctionSignature::variadic(rils_frontend::Type::Unit),
        "std::io",
        move |arguments| {
            assert_eq!(arguments.len(), 2);
            assert_eq!(arguments[0].get_cloned::<String>().unwrap(), "raw {}");
            assert_eq!(arguments[1].get_cloned::<i32>().unwrap(), 42);
            *recorded.borrow_mut() += 1;
            Ok(rils_execution::value::native_unit().into())
        },
    )
    .unwrap();
    for module in [&module, &loaded] {
        module.execute_value_with_host(&host).unwrap();
    }
    assert_eq!(*calls.borrow(), 2);
}

#[test]
fn declared_output_uses_one_policy_for_macros_and_paths() {
    let source = include_str!("fixtures/builtin_entries/output.rils");
    let output = Rc::new(RefCell::new(Vec::new()));
    let mut engine = rils_runtime::Engine::new();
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
            ("label:002a".into(), false),
            ("".into(), true),
            ("label".into(), true),
            ("path:label".into(), true),
            ("path:9".into(), false)
        ]
    );
    let module = compile(source).unwrap();
    assert!(
        module
            .execute_value_with_host(&BytecodeHost::standard())
            .is_err()
    );
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let mut host = BytecodeHost::standard();
    let captured = output.clone();
    host.set_output_handler(move |text, newline| {
        captured.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    })
    .unwrap();
    for module in [&module, &loaded] {
        assert_eq!(
            module
                .execute_value_with_host(&host)
                .unwrap()
                .get_cloned::<bool>(),
            Ok(true)
        );
        assert_eq!(output.take(), expected);
    }
}

#[test]
fn declared_core_entries_preserve_types_references_and_clone() {
    for source in [
        include_str!("fixtures/builtin_entries/types.rils"),
        include_str!("fixtures/builtin_entries/variants.rils"),
    ] {
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for value in [
            rils_runtime::eval_value(source).unwrap(),
            module.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true));
        }
    }
}

#[test]
fn entry_errors_keep_the_message_and_source_span_on_all_backends() {
    for (source, message) in [
        (
            include_str!("fixtures/builtin_entries/assert_failure.rils"),
            "declared assertion",
        ),
        (
            include_str!("fixtures/builtin_entries/assert_default.rils"),
            "assertion failed",
        ),
        (
            include_str!("fixtures/builtin_entries/assert_display.rils"),
            "custom assertion",
        ),
        (
            include_str!("fixtures/builtin_entries/invalid_bool.rils"),
            "expects bool",
        ),
        (
            include_str!("fixtures/builtin_entries/output_failure.rils"),
            "sink unavailable",
        ),
    ] {
        let mut engine = rils_runtime::Engine::new();
        engine.set_output_handler(|_, _| Err("sink unavailable".into()));
        let error = engine.eval_value(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        let mut host = BytecodeHost::standard();
        host.set_output_handler(|_, _| Err("sink unavailable".into()))
            .unwrap();
        for module in [&module, &loaded] {
            let error = module.execute_value_with_host(&host).unwrap_err();
            assert!(error.message.contains(message), "{error}");
            assert!(error.span.end > error.span.start, "{error}");
        }
    }
}

#[test]
fn error_output_uses_independent_stderr_handler_and_requires_std_io() {
    let source = include_str!("fixtures/builtin_entries/error_output.rils");
    let stdout = Rc::new(RefCell::new(Vec::new()));
    let stderr = Rc::new(RefCell::new(Vec::new()));

    let mut engine = rils_runtime::Engine::new();
    let out_capture = stdout.clone();
    let err_capture = stderr.clone();
    engine.set_output_handler(move |text, newline| {
        out_capture.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    });
    engine.set_error_output_handler(move |text, newline| {
        err_capture.borrow_mut().push((text.to_owned(), newline));
        Ok(())
    });
    assert_eq!(
        engine.eval_value(source).unwrap().get_cloned::<bool>(),
        Ok(true)
    );
    let expected_out = vec![("out:tag".to_owned(), true)];
    let expected_err = vec![
        ("err:tag:0f".to_owned(), false),
        ("".to_owned(), true),
        ("warn:tag".to_owned(), true),
        ("path:tag".to_owned(), true),
        ("raw:3".to_owned(), false),
    ];
    assert_eq!(stdout.take(), expected_out);
    assert_eq!(stderr.take(), expected_err);

    // Denying `std::io` rejects `eprint!` / `eprintln!` in both interpreter and bytecode.
    let deny_io =
        rils_project::StdPermissions::Deny(std::collections::BTreeSet::from(
            ["std::io".to_owned()],
        ));
    engine.set_std_permissions(deny_io.clone());
    assert!(engine.eval_value("eprintln!(\"blocked\");").is_err());

    let module = compile(source).unwrap();
    assert!(
        module
            .execute_value_with_host(&BytecodeHost::standard())
            .is_err()
    );
    let denied_host = BytecodeHost::with_std_permissions(&deny_io).unwrap();
    assert!(module.execute_value_with_host(&denied_host).is_err());

    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();

    // Test both registration orders to ensure setting one handler preserves the other.
    for error_first in [false, true] {
        let mut host = BytecodeHost::standard();
        let out_capture = stdout.clone();
        let err_capture = stderr.clone();
        if error_first {
            host.set_error_output_handler(move |text, newline| {
                err_capture.borrow_mut().push((text.to_owned(), newline));
                Ok(())
            })
            .unwrap();
            host.set_output_handler(move |text, newline| {
                out_capture.borrow_mut().push((text.to_owned(), newline));
                Ok(())
            })
            .unwrap();
        } else {
            host.set_output_handler(move |text, newline| {
                out_capture.borrow_mut().push((text.to_owned(), newline));
                Ok(())
            })
            .unwrap();
            host.set_error_output_handler(move |text, newline| {
                err_capture.borrow_mut().push((text.to_owned(), newline));
                Ok(())
            })
            .unwrap();
        }
        for module in [&module, &loaded] {
            assert_eq!(
                module
                    .execute_value_with_host(&host)
                    .unwrap()
                    .get_cloned::<bool>(),
                Ok(true)
            );
            assert_eq!(stdout.take(), expected_out);
            assert_eq!(stderr.take(), expected_err);
        }
    }

    // Error sink failures propagate with source spans on all backends.
    let fail_source = "eprintln!(\"boom\");";
    let mut engine = rils_runtime::Engine::new();
    engine.set_error_output_handler(|_, _| Err("stderr sink down".into()));
    let err = engine.eval_value(fail_source).unwrap_err().to_string();
    assert!(err.contains("stderr sink down"), "{err}");

    let fail_module = compile(fail_source).unwrap();
    let mut host = BytecodeHost::standard();
    host.set_error_output_handler(|_, _| Err("stderr sink down".into()))
        .unwrap();
    let err = fail_module.execute_value_with_host(&host).unwrap_err();
    assert!(err.message.contains("stderr sink down"), "{err}");
    assert!(err.span.end > err.span.start, "{err}");
}
