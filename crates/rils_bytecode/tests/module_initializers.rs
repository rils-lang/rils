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
fn scalar_constant_patterns_compare_the_value() {
    let source = include_str!("fixtures/module_initializers/constant_pattern.rils");
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        Engine::new().eval_value(source).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn scalar_constant_patterns_resolve_across_files() {
    let entry = fixture("constant_patterns/main.rils");
    let compiled = compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        Engine::new().eval_file_value(&entry).unwrap(),
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn scalar_constant_patterns_retain_their_type_and_value() {
    for (ty, yes, no) in [
        ("bool", "true", "false"),
        ("char", "'a'", "'b'"),
        ("&str", "\"ready\"", "\"later\""),
        ("i8", "1i8", "2i8"),
        ("i16", "7i16", "8i16"),
        ("i32", "7i32", "8i32"),
        ("i64", "7i64", "8i64"),
        ("i128", "7i128", "8i128"),
        ("isize", "7isize", "8isize"),
        ("u8", "7u8", "8u8"),
        ("u16", "7u16", "8u16"),
        ("u32", "7u32", "8u32"),
        ("u64", "7u64", "8u64"),
        ("u128", "7u128", "8u128"),
        ("usize", "7usize", "8usize"),
        ("f32", "1.5f32", "2.5f32"),
        ("f64", "1.5f64", "2.5f64"),
    ] {
        let source = format!(
            "const K: {ty} = {yes}; fn hit(v: {ty}) -> bool {{ match v {{ K => true, _ => false }} }} hit({yes}) && !hit({no})"
        );
        let compiled = compile(&source).unwrap_or_else(|e| panic!("{ty}: {e}"));
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            Engine::new().eval_value(&source).unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{ty}");
        }
    }
    let source = "const K: () = (); match () { K => true, _ => false }";
    assert_eq!(
        Engine::new()
            .eval_value(source)
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
    assert_eq!(
        compile(source)
            .unwrap()
            .execute_value()
            .unwrap()
            .get_cloned::<bool>(),
        Ok(true)
    );
}

#[test]
fn retained_functions_and_new_evaluations_resolve_constant_patterns() {
    let mut engine = Engine::new();
    engine
        .eval_value(
            "const K: i32 = 1; fn hit(v: i32) -> bool { match v { K => true, _ => false } }",
        )
        .unwrap();
    for source in ["hit(1) && !hit(2)", "match 2i32 { K => false, _ => true }"] {
        assert_eq!(
            engine.eval_value(source).unwrap().get_cloned::<bool>(),
            Ok(true),
            "{source}"
        );
    }
}

#[test]
fn scalar_constant_patterns_reject_invalid_data_even_in_unselected_arms() {
    for (declaration, pattern, expected) in [
        (
            "const ITEM: (i32, i32) = (1, 2);",
            "ITEM",
            "tuple pattern cannot match value of type `i32`",
        ),
        (
            "const ITEM: [i32; 2] = [1, 2];",
            "ITEM",
            "array pattern cannot match value of type `i32`",
        ),
        ("static ITEM: i32 = 1;", "ITEM", "static `ITEM`"),
        ("static mut ITEM: i32 = 1;", "ITEM", "static `ITEM`"),
        (
            "mod hidden { const ITEM: i32 = 1; }",
            "hidden::ITEM",
            "private",
        ),
    ] {
        let source =
            format!("{declaration} match 0i32 {{ 0i32 => true, {pattern} => false, _ => true }}");
        let interpreted = Engine::new().eval_value(&source).unwrap_err();
        let compiled = compile(&source)
            .err()
            .expect("invalid constant pattern compiled");
        for (message, span) in [
            (interpreted.to_string(), interpreted.span()),
            (compiled.message, compiled.span),
        ] {
            assert!(message.contains(expected), "{source}: {message}");
            assert_eq!(&source[span.start..span.end], pattern);
        }
    }
}

#[test]
fn module_functions_share_owned_storage_for_one_execution() {
    for path in [
        "private_state.rils",
        "move_and_borrow.rils",
        "modules/main.rils",
    ] {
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
fn a_qualified_non_copy_static_requires_an_explicit_clone() {
    let source = include_str!("fixtures/module_initializers/moved_binding.rils");
    for message in [
        Engine::new().eval_value(source).unwrap_err().to_string(),
        compile(source).err().unwrap().message,
    ] {
        assert!(
            message.contains("unsupported constant data type"),
            "{message}"
        );
    }
}

#[test]
fn explicit_file_entries_run_once_in_source_order_on_each_execution() {
    for (path, expected) in [
        (
            "inline.rils",
            &["root 1", "outer 2", "inner 3", "outer 2", "root 1"][..],
        ),
        (
            "project/src/main.rils",
            &["main", "provider", "consumer 42"][..],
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
    let source = format!("{inline}\ncheck()");
    let interpreted = Engine::new().eval_value(&source).unwrap_err();
    let error = compile(&source).unwrap().execute_value().unwrap_err();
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

#[test]
fn file_entries_select_only_the_requested_body() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_entries");
    for (path, expected) in [
        ("configured/src/main.rils", 42),
        ("configured/src/other.rils", 99),
        ("configured/src/shadow.rils", 42),
        ("configured/src/library.rils", 7),
        ("standalone/lib_main.rils", 42),
    ] {
        let entry = fixtures.join(path);
        assert_eq!(
            Engine::new()
                .eval_file_value(&entry)
                .unwrap()
                .get_cloned::<i32>(),
            Ok(expected),
            "{path}"
        );
        let module = compile_file(&entry).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for image in [&module, &loaded] {
            assert_eq!(
                image.execute_value().unwrap().get_cloned::<i32>(),
                Ok(expected),
                "{path}"
            );
        }
    }
}

#[test]
fn invalid_file_entries_report_the_source_of_the_violation() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_entries");
    for (path, message) in [
        ("configured/src/invalid_import.rils", "other.rils"),
        ("configured/src/invalid_glob.rils", "other.rils"),
        ("configured/src/invalid_path.rils", "other.rils"),
        ("configured/src/mixed.rils", "top-level executable"),
        ("configured/src/capture.rils", "local"),
        ("standalone/illegal.rils", "worker.rils"),
    ] {
        let entry = fixtures.join(path);
        let interpreted = Engine::new().eval_file_value(&entry).unwrap_err();
        let compiled = compile_file(&entry).err().expect(path);
        assert!(
            interpreted.to_string().contains(message),
            "{path}: {interpreted}"
        );
        assert!(compiled.message.contains(message), "{path}: {compiled}");
        assert_eq!(interpreted.span(), compiled.span, "{path}");
        assert!(compiled.span.end > compiled.span.start, "{path}");
    }
}

#[test]
fn library_assets_can_compile_without_an_execution_entry() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/file_entries/standalone/no_main.rils");
    assert!(
        Engine::new()
            .eval_file_value(&file)
            .unwrap_err()
            .to_string()
            .contains("fn main()")
    );
    let module = compile_file(file).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [&module, &loaded] {
        assert!(
            image
                .execute_value()
                .unwrap_err()
                .message
                .contains("fn main()")
        );
        assert_eq!(
            image
                .call_value("answer", vec![])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(42)
        );
    }
}

#[test]
fn library_packaging_excludes_sibling_scripts() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_entries/library");
    let library = rils_bytecode::compile_library(&project).unwrap();
    assert_eq!(
        library
            .module()
            .call_value("api::answer", vec![])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    assert!(library.module().execute_value().is_err());
    let error = rils_bytecode::compile_library(project.join("src/a_script.rils"))
        .err()
        .expect("script cannot be bundled as a library");
    assert!(error.message.contains("script"), "{error}");
}

#[test]
fn declared_data_is_available_before_entry_and_isolated_by_instance() {
    let source = include_str!("fixtures/module_initializers/static_data.rils");
    let interpreted = Engine::new().eval_value(source).unwrap();
    assert_eq!(interpreted.get_cloned::<i32>(), Ok(42));
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for image in [module, loaded] {
        assert_eq!(image.execute_value().unwrap().get_cloned::<i32>(), Ok(42));
        let a = image.instantiate();
        let b = image.instantiate();
        for (instance, expected) in [(&a, 41), (&a, 42), (&b, 41)] {
            assert_eq!(
                instance
                    .call_value("tick", vec![])
                    .unwrap()
                    .get_cloned::<i32>(),
                Ok(expected)
            );
        }
    }
}

#[test]
fn data_initializers_are_checked_even_when_unused() {
    for (source, message) in [
        ("const A: i32 = B; const B: i32 = A;", "cycle"),
        ("static S: i32 = 1; const C: i32 = S;", "cannot read static"),
        ("static S: i32 = 1 + 2;", "constant initializer"),
        ("const C: u8 = 256;", "outside"),
        ("const C: bool = 1;", "declared type"),
    ] {
        let compiled = compile(source).err().expect("invalid constant compiled");
        assert!(compiled.message.contains(message), "{compiled}");
        let error = Engine::new().eval_value(source).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn data_places_respect_visibility_ownership_and_mutability() {
    for (source, message) in [
        ("mod m { static N: i32 = 1; } m::N", "private"),
        ("mod m { pub const N: i32 = 1; } m::N = 2;", "immutable"),
        (
            "mod m { pub static N: [i32; 1] = [0]; } fn check() { let p = &mut m::N[0usize]; }",
            "immutable",
        ),
        (
            r#"mod m { pub static S: (string, i32) = ("x", 0); } let s = m::S.0;"#,
            "unsupported constant data type",
        ),
        (
            "static mut N: i32 = 0; fn leak() -> &mut i32 { &mut N }",
            "cannot be returned",
        ),
        (
            "const A: i32 = 1; fn f(){ const B: i32 = A; }",
            "module scope",
        ),
        ("mod m { let x = 1; }", "declarations only"),
        (r#"mod m { println!("hello"); }"#, "declarations only"),
    ] {
        let interpreted = Engine::new().eval_value(source).unwrap_err();
        let compiled = compile(source).err().expect("invalid data place compiled");
        assert!(
            interpreted.to_string().contains(message),
            "{source}: {interpreted}"
        );
        assert!(compiled.message.contains(message), "{source}: {compiled}");
    }
}
