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
