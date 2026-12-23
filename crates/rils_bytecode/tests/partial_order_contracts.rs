use rils_bytecode::{BytecodeModule, compile};

#[test]
fn generic_parent_arguments_keep_cross_file_identity() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/comparison_contracts/project/main.rils");
    let interpreted = rils_runtime::Engine::new().eval_file_value(&entry).unwrap();
    let module = rils_bytecode::compile_file(&entry).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        interpreted,
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

fn assert_success(source: &str) {
    let interpreted =
        rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let compiled = compile(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, result) in [
        ("interpreter", Ok(interpreted)),
        ("vm", compiled.execute_value()),
        ("loaded", loaded.execute_value()),
    ] {
        assert_eq!(
            result
                .unwrap_or_else(|error| panic!("{source}\n{error}"))
                .get_cloned::<bool>(),
            Ok(true),
            "{backend}: {source}"
        );
    }
}

#[test]
fn distinct_rhs_bounds_and_overrides_preserve_trait_identity() {
    assert_success(include_str!(
        "fixtures/comparison_contracts/partial_ord_rhs.rils"
    ));
}

#[test]
fn ordering_operators_keep_the_trait_when_inherent_methods_shadow_it() {
    assert_success(include_str!(
        "fixtures/comparison_contracts/partial_ord_inherent.rils"
    ));
}

#[test]
fn generic_implementations_preserve_both_operand_types() {
    assert_success(include_str!(
        "fixtures/comparison_contracts/partial_ord_generic_impl.rils"
    ));
}

fn assert_rejected(source: &str, expected: &str) {
    let interpreted = match rils_runtime::eval_value(source) {
        Err(error) => error.to_string(),
        Ok(value) => panic!("invalid source accepted: {source}\n{value:?}"),
    };
    let compiled = compile(source)
        .err()
        .expect("invalid comparison compiled")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(error.contains(expected), "{source}\n{error}");
    }
}

#[test]
fn comparison_requires_the_actual_rhs_and_the_equality_supertrait() {
    for expression in [
        "Left { value: 1 } < Other { value: 2 }",
        "Right { value: 1 } < Left { value: 2 }",
        "fn invalid<T, U>(a: T, b: U) -> bool { a < b } true",
        "fn invalid<T: PartialOrd, U>(a: T, b: U) -> bool { a < b } true",
    ] {
        assert_rejected(
            &include_str!("fixtures/comparison_contracts/partial_ord_invalid.rils")
                .replace("__EXPRESSION__", expression),
            "PartialOrd",
        );
    }
    assert_rejected(
        include_str!("fixtures/comparison_contracts/partial_ord_missing_super.rils"),
        "PartialEq",
    );
}

#[test]
fn user_supertraits_keep_comparison_arguments_and_inherited_methods() {
    assert_success(include_str!(
        "fixtures/comparison_contracts/partial_ord_supertrait.rils"
    ));
}

#[test]
fn primitive_operators_methods_and_ufcs_agree_at_boundaries() {
    let mut cases = Vec::new();
    for ty in [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    ] {
        cases.push((
            ty,
            format!("{ty}::MIN"),
            format!("{ty}::MAX"),
            true,
            false,
            false,
        ));
    }
    for ty in ["f32", "f64"] {
        cases.push((
            ty,
            format!("{ty}::NEG_INFINITY"),
            format!("{ty}::INFINITY"),
            true,
            false,
            false,
        ));
        cases.push((
            ty,
            format!("{ty}::NAN"),
            format!("1.0{ty}"),
            false,
            false,
            false,
        ));
        cases.push((
            ty,
            format!("-0.0{ty}"),
            format!("0.0{ty}"),
            false,
            true,
            false,
        ));
    }
    for (ty, a, b, less, equal) in [
        ("bool", "false", "true", true, false),
        ("char", "'a'", "'z'", true, false),
        (
            "string",
            "\"a\".to_string()",
            "\"z\".to_string()",
            true,
            false,
        ),
        ("&str", "\"a\"", "\"z\"", true, false),
        ("()", "()", "()", false, true),
    ] {
        cases.push((ty, a.into(), b.into(), less, equal, false));
    }
    for (ty, a, b, less, equal, greater) in cases {
        let source = include_str!("fixtures/comparison_contracts/primitive_matrix.rils")
            .replace("__TYPE__", ty)
            .replace("__LEFT__", &a)
            .replace("__RIGHT__", &b)
            .replace("__LESS__", &less.to_string())
            .replace("__EQUAL__", &equal.to_string())
            .replace("__GREATER__", &greater.to_string());
        assert_success(&source);
    }
}
