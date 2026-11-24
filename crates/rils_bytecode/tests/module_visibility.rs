use rils_bytecode::{BytecodeModule, compile};

#[test]
fn module_let_access_is_rejected_before_initialization() {
    let template = include_str!("fixtures/module_visibility/private_let.rils");
    for access in [
        "let copy = counter;",
        "counter = 4;",
        "fn borrow_it() { let ptr = &mut counter; }",
        "let copy = super::counter;",
        "fn read() -> i32 { crate::counter }",
        "use super::counter as unused;",
        "mod nested { let copy = counter; }",
        "pub mod data { let counter = 1; } use self::data as alias; let copy = alias::counter;",
        "pub mod data { let counter = 1; pub use self::counter as published; }",
    ] {
        let source = template.replace("ACCESS", access);
        let mut engine = rils_runtime::Engine::new();
        engine.set_output_handler(|_, _| panic!("ran initializer before checking privacy"));
        let interpreted = engine.eval_value(&source).unwrap_err();
        let compiled = compile(&source).err().expect("accepted private binding");
        for (message, span) in [
            (interpreted.to_string(), interpreted.span()),
            (compiled.message, compiled.span),
        ] {
            assert!(
                message.contains("private") && message.contains("counter"),
                "{access}: {message}"
            );
            assert!(
                source[span.start..span.end].contains("counter"),
                "{access}: {span:?}"
            );
        }
    }
}

#[test]
fn module_let_shadowing_agrees_across_backends() {
    let source = include_str!("fixtures/module_visibility/local_lets.rils");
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

#[test]
fn file_module_with_executable_statements_is_rejected_at_mod() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/module_visibility/files/private_let/main.rils");
    let compiled = rils_bytecode::compile_file(&path)
        .err()
        .expect("accepted private binding");
    let interpreted = rils_runtime::Engine::new()
        .eval_file_value(path)
        .unwrap_err();
    for (message, span) in [
        (compiled.message, compiled.span),
        (interpreted.to_string(), interpreted.span()),
    ] {
        assert!(
            message.contains("cannot import script") && message.contains("child.rils"),
            "{message}"
        );
        assert_eq!(
            &include_str!("fixtures/module_visibility/files/private_let/main.rils")
                [span.start..span.end],
            "child"
        );
    }
}

#[test]
fn private_functions_are_rejected_before_execution_or_bytecode_emission() {
    for (name, source) in [
        (
            "direct",
            include_str!("fixtures/module_visibility/direct.rils"),
        ),
        (
            "generic",
            include_str!("fixtures/module_visibility/generic.rils"),
        ),
        (
            "value",
            include_str!("fixtures/module_visibility/value.rils"),
        ),
        (
            "import",
            include_str!("fixtures/module_visibility/import.rils"),
        ),
        (
            "module_alias",
            include_str!("fixtures/module_visibility/module_alias.rils"),
        ),
        (
            "private_alias",
            include_str!("fixtures/module_visibility/private_alias.rils"),
        ),
        ("glob", include_str!("fixtures/module_visibility/glob.rils")),
        (
            "reexport",
            include_str!("fixtures/module_visibility/reexport.rils"),
        ),
        (
            "own_reexport",
            include_str!("fixtures/module_visibility/own_reexport.rils"),
        ),
        (
            "root_reexport",
            include_str!("fixtures/module_visibility/root_reexport.rils"),
        ),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap_err();
        assert!(
            interpreted.to_string().contains("private"),
            "{name}: {interpreted}"
        );
        let compiled = compile(source)
            .err()
            .unwrap_or_else(|| panic!("{name}: accepted private function"));
        assert!(
            compiled.message.contains("private")
                || (name == "glob" && compiled.message.contains("undefined name `hidden`")),
            "{name}: {compiled}"
        );
        for span in [interpreted.span(), compiled.span] {
            assert!(
                span.start < span.end && span.end <= source.len(),
                "{name}: {span:?}"
            );
        }
    }
}

#[test]
fn forward_function_imports_agree_before_and_after_loading() {
    let source = include_str!("fixtures/module_visibility/forward_functions.rils");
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

#[test]
fn forward_globs_reject_conflicting_function_identities() {
    let source = include_str!("fixtures/module_visibility/ambiguous_forward_glob.rils");
    for error in [
        compile(source).err().expect("conflict").to_string(),
        rils_runtime::eval_value(source).unwrap_err().to_string(),
    ] {
        assert!(
            error.contains("read")
                && (error.contains("ambiguous") || error.contains("already defined")),
            "{error}"
        );
    }
}

#[test]
fn legal_function_paths_and_default_bodies_agree_in_every_backend() {
    let source = include_str!("fixtures/module_visibility/legal.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap();
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn file_modules_preserve_visibility_and_default_method_definition_scopes() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/module_visibility");
    for path in ["files/denied/main.rils", "project/src/main.rils"] {
        let entry = root.join(path);
        let error = rils_runtime::Engine::new()
            .eval_file_value(&entry)
            .unwrap_err();
        assert!(error.to_string().contains("private"), "{path}: {error}");
        assert!(
            error.render("entry", "").contains("consumer.rils"),
            "{path}: {error:?}"
        );
        let error = rils_bytecode::compile_file(entry).err().expect(path);
        assert!(error.message.contains("private"), "{path}: {error}");
        assert_ne!(error.span.start, error.span.end);
    }
    let entry = root.join("files/allowed/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = rils_bytecode::compile_file(entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}
