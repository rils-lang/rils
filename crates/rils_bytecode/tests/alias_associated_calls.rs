use rils_bytecode::{BytecodeModule, compile};

#[test]
fn numeric_aliases_keep_their_identity_across_files() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/alias_associated_calls/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let compiled = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

#[test]
fn constants_are_values_and_members_are_specific_to_the_declared_owner() {
    for (ty, expression) in [
        ("i8", "Number::MAX()"),
        ("i8", "1i8.MAX()"),
        ("i8", "Number::EPSILON"),
        ("f32", "Number::BITS"),
        ("i8", "Number::missing"),
    ] {
        let source = include_str!("fixtures/alias_associated_calls/invalid.rils")
            .replace("__TYPE__", ty)
            .replace("__EXPRESSION__", expression);
        assert!(rils_runtime::eval_value(&source).is_err(), "{source}");
        assert!(compile(&source).is_err(), "{source}");
    }
}

#[test]
fn numeric_aliases_resolve_values_functions_and_trait_methods() {
    for ty in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64",
    ] {
        let source = if ty.starts_with('f') {
            include_str!("fixtures/alias_associated_calls/float.rils")
        } else {
            include_str!("fixtures/alias_associated_calls/integer.rils")
        }
        .replace("__TYPE__", ty);
        assert_success(&source);
    }
}

fn assert_success(source: &str) {
    let interpreted =
        rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let compiled = compile(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        compiled.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
    }
}

#[test]
fn alias_associated_calls_match_all_backends() {
    for source in [
        include_str!("fixtures/alias_associated_calls/constructors.rils"),
        include_str!("fixtures/alias_associated_calls/methods.rils"),
        include_str!("fixtures/alias_associated_calls/modules.rils"),
    ] {
        let interpreted = rils_runtime::eval_value(source).unwrap();
        let compiled = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        for value in [
            interpreted,
            compiled.execute_value().unwrap(),
            loaded.execute_value().unwrap(),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{source}");
        }
    }
}
