use rils_bytecode::{BytecodeModule, compile};

#[test]
fn restricted_declarations_fields_and_reexports_agree_across_backends() {
    let template = include_str!("fixtures/module_visibility/restricted.rils");
    let source = template.replace("BODY", "area::reader::run()");
    assert_eq!(
        rils_runtime::eval_value(&source)
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    let module = compile(&source).unwrap();
    assert!(module.call_value("area::store::hook", vec![]).is_err());
    assert!(module.call_value("area::store::build", vec![]).is_err());
    assert_eq!(
        module
            .call_value("area::reader::external", vec![])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    assert_eq!(
        BytecodeModule::from_bytes(&module.to_bytes().unwrap())
            .unwrap()
            .execute_value()
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    for (source, expected) in [
        (template.replace("BODY", "area::store::build()"), "private"),
        (
            template
                .replace("BODY", "0")
                .replace("packet.value + super::adjustment()", "packet.secret"),
            "pub(self)",
        ),
        (
            template
                .replace("BODY", "0")
                .replace("pub(in self) use self::store", "pub use self::store"),
            "private",
        ),
        (
            template.replace("BODY", "0").replace(
                "pub(in crate::area) value",
                "pub(in crate::area::reader) value",
            ),
            "ancestor",
        ),
        (
            template
                .replace("BODY", "0")
                .replace("pub(in self) use self::store", "pub(crate) use self::store"),
            "private",
        ),
        ("pub(super) struct Record;".into(), "package root"),
        ("mod api { pub fn item() -> i32 { 1 } } mod bridge { pub(self) use crate::api::*; } bridge::item()".into(), "private"),
        ("mod api { pub struct Item; } mod bridge { pub(self) use crate::api::Item as Alias; } fn make() -> bridge::Alias { api::Item }".into(), "private"),
        ("pub(in some::path) fn read() {}".into(), "must start"),
        ("pub() fn read() {}".into(), "expected"),
        ("pub(crate) let hidden = 1;".into(), "only allowed"),
    ] {
        let interpreted = rils_runtime::eval_value(&source).unwrap_err();
        let compiled = compile(&source).err().expect("invalid visibility accepted");
        for message in [interpreted.to_string(), compiled.message] {
            assert!(message.contains(expected), "{source}: {message}");
        }
    }
}

#[test]
fn struct_field_visibility_applies_to_places_literals_and_nested_patterns() {
    let template = include_str!("fixtures/module_visibility/fields.rils");
    for body in [
        "let p = make(); p.hidden",
        "let mut p = make(); p.hidden = 1; 0",
        "let p = make(); let r = &p.hidden; *r",
        "Alias { shared: 1, hidden: 2 }.shared",
        "match Some(make()) { Some(Alias { shared: _, hidden: n }) => n, None => 0 }",
    ] {
        let source = template.replace("BODY", body);
        let interpreted = rils_runtime::eval_value(&source).unwrap_err();
        let compiled = compile(&source).err().expect("accepted private field");
        for (message, span) in [
            (interpreted.to_string(), interpreted.span()),
            (compiled.message, compiled.span),
        ] {
            assert!(
                message.contains("field `hidden`") && message.contains("private"),
                "{body}: {message}"
            );
            assert_eq!(&source[span.start..span.end], "hidden");
        }
    }
    let source = template.replace("BODY", "make().shared + model::nested::read()");
    let module = compile(&source).unwrap();
    let disk = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(&source).unwrap(),
        module.execute_value().unwrap(),
        disk.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(42));
    }
}

#[test]
fn crate_visible_fields_follow_path_dependency_ownership() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/module_visibility/field_packages/app/src");
    let public = root.join("main.rils");
    let module = rils_bytecode::compile_file(&public).unwrap();
    assert_eq!(module.execute_value().unwrap().get_cloned::<i32>(), Ok(42));
    assert_eq!(
        rils_runtime::Engine::new()
            .eval_file_value(public)
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    let denied = root.join("denied_fn.rils");
    let error = rils_bytecode::compile_file(&denied)
        .err()
        .expect("accepted dependency internal function");
    assert!(error.message.contains("private"), "{error}");
    let error = rils_runtime::Engine::new()
        .eval_file_value(denied)
        .unwrap_err();
    assert!(error.to_string().contains("private"), "{error}");
    let private = root.join("denied.rils");
    let compiled = rils_bytecode::compile_file(&private)
        .err()
        .expect("dependency field was accessible");
    let interpreted = rils_runtime::Engine::new()
        .eval_file_value(private)
        .unwrap_err();
    for message in [compiled.message, interpreted.to_string()] {
        assert!(
            message.contains("field `internal`") && message.contains("declaring package"),
            "{message}"
        );
    }
}

#[test]
fn module_let_access_is_rejected_before_initialization() {
    let template = include_str!("fixtures/module_visibility/private_let.rils");
    for access in [
        "fn read() -> i32 { counter }",
        "fn set() { counter = 4; }",
        "fn borrow_it() { let ptr = &mut counter; }",
        "fn direct() -> i32 { super::counter }",
        "fn read() -> i32 { crate::counter }",
        "use super::counter as unused;",
        "mod nested { fn check() { let copy = counter; } }",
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
