use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use rils_bytecode::{BytecodeHost, BytecodeModule, compile, compile_file};
use rils_runtime::Engine;

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/module_initializers")
        .join(path)
}

#[test]
fn module_functions_share_owned_storage_for_one_execution() {
    for path in ["private_state.rils", "move_and_borrow.rils"] {
        let entry = fixture(path);
        assert_eq!(
            Engine::new()
                .eval_file_value(&entry)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(42),
            "{path}"
        );
        let module = compile_file(&entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for image in [&module, &loaded, &loaded] {
            assert_eq!(
                image.execute_value().unwrap().get_cloned::<i32>(),
                Ok(42),
                "{path}"
            );
        }
    }
}

#[test]
fn module_initialization_is_checked_at_the_access_even_for_host_calls() {
    let source = include_str!("fixtures/module_initializers/late_binding.rils");
    let interpreted = Engine::new().eval_value(source).unwrap_err();
    assert!(
        interpreted.to_string().contains("before initialization"),
        "{interpreted}"
    );
    let at = interpreted.span();
    assert_eq!(&source[at.start..at.end], "state");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        let flag =
            |value| rils_execution::value::Value::from(rils_execution::value::native_bool(value));
        assert_eq!(
            image
                .call_value("choose", vec![flag(false)])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(0)
        );
        for error in [
            image.execute_value().unwrap_err(),
            image.call_value("choose", vec![flag(true)]).unwrap_err(),
        ] {
            assert!(error.message.contains("before initialization"), "{error}");
            assert_eq!((error.span.start, error.span.end), (at.start, at.end));
        }
    }
}

#[test]
fn a_qualified_non_copy_read_moves_the_module_binding() {
    let source = include_str!("fixtures/module_initializers/moved_binding.rils");
    let error = Engine::new().eval_value(source).unwrap_err();
    assert!(error.to_string().contains("moved"), "{error}");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        let error = image.execute_value().unwrap_err();
        assert!(
            error.message.contains("moved") || error.message.contains("uninitialized"),
            "{error}"
        );
    }
}

#[test]
fn initializers_run_once_in_order_on_each_execution() {
    for (path, expected) in [
        (
            "inline.rils",
            &["root 1", "outer 2", "inner 3", "outer 2", "root 1"][..],
        ),
        (
            "project/src/main.rils",
            &["provider", "consumer 42", "entry module", "main"][..],
        ),
    ] {
        let entry = fixture(path);
        let output = Rc::new(RefCell::new(Vec::new()));
        let recorded = output.clone();
        let capture = move |text: &str, _: bool| {
            recorded.borrow_mut().push(text.to_owned());
            Ok(())
        };
        let mut engine = Engine::new();
        engine.set_output_handler(capture.clone());
        let value = engine.eval_file_value(&entry).unwrap();
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
        assert_eq!(output.take(), expected, "{path}");

        let mut host = BytecodeHost::standard();
        host.set_output_handler(capture).unwrap();
        let module = compile_file(entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for image in [&module, &loaded, &loaded] {
            let value = image.execute_value_with_host(&host).unwrap();
            assert_eq!(value.get_cloned::<i32>(), Ok(42));
            assert_eq!(output.take(), expected, "{path}");
        }
    }
}

#[test]
fn source_compilation_runs_inline_modules_and_reports_unloaded_modules() {
    let inline = include_str!("fixtures/module_initializers/failure/dependency.rils");
    let interpreted = Engine::new().eval_value(inline).unwrap_err();
    let error = compile(inline).unwrap().execute_value().unwrap_err();
    assert!(error.message.contains("assertion failed"), "{error}");
    assert_eq!(
        error.span.start..error.span.end,
        interpreted.span().start..interpreted.span().end
    );

    let external = include_str!("fixtures/module_initializers/failure/main.rils");
    let error = compile(external).err().expect("a file loader is required");
    assert!(error.message.contains("compile_file"), "{error}");
    assert_eq!(
        &external[error.span.start..error.span.end],
        "mod dependency;"
    );
}

#[test]
fn failed_initializer_reports_its_source_in_all_backends() {
    let entry = fixture("failure/main.rils");
    let mut engine = Engine::new();
    engine.set_output_handler(|_, _| panic!("ran past failed initializer"));
    let interpreted = engine.eval_file_value(&entry).unwrap_err();
    assert!(
        interpreted.to_string().contains("assertion failed"),
        "{interpreted}"
    );
    let span = interpreted.span();
    let source = include_str!("fixtures/module_initializers/failure/dependency.rils");
    assert_eq!(&source[span.start..span.end], "assert");

    let mut host = BytecodeHost::standard();
    host.set_output_handler(|_, _| panic!("ran past failed initializer"))
        .unwrap();
    let module = compile_file(entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        let error = image.execute_value_with_host(&host).unwrap_err();
        assert!(error.message.contains("assertion failed"), "{error}");
        assert_eq!(error.span, span);
        assert!(
            image
                .sources()
                .iter()
                .any(|file| file.id == span.source && file.name.ends_with("dependency.rils"))
        );
    }
}
