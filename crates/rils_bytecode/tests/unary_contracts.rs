use rils_bytecode::{BytecodeModule, compile};

const INTEGERS: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
];
const OPERATORS: &[(&str, &str, &str, &str)] =
    &[("Neg", "neg", "-", "-20"), ("Not", "not", "!", "-21")];

fn assert_success(source: &str) {
    let interpreted =
        rils_runtime::eval_value(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let compiled = compile(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for result in [
        Ok(interpreted),
        compiled.execute_value(),
        loaded.execute_value(),
    ] {
        assert_eq!(
            result
                .unwrap_or_else(|error| panic!("{source}\n{error}"))
                .get_cloned::<bool>(),
            Ok(true),
            "{source}"
        );
    }
}

fn substitute(source: &str, contract: (&str, &str, &str, &str)) -> String {
    let (name, method, op, expected) = contract;
    source
        .replace("__TRAIT__", name)
        .replace("__METHOD__", method)
        .replace("__OP__", op)
        .replace("__EXPECTED__", expected)
}

#[test]
fn native_operators_methods_ufcs_and_function_values_agree() {
    for ty in INTEGERS.iter().copied().chain(["f32", "f64", "bool"]) {
        for &(name, method, op, _) in OPERATORS {
            if (name == "Neg" && (ty.starts_with('u') || ty == "bool"))
                || (name == "Not" && ty.starts_with('f'))
            {
                continue;
            }
            let (input, expected) = if ty == "bool" {
                ("false", "true")
            } else if name == "Not" {
                (
                    "0",
                    if ty.starts_with('u') {
                        "Number::MAX"
                    } else {
                        "-1"
                    },
                )
            } else if ty.starts_with('f') {
                ("20.0", "-20.0")
            } else {
                ("20", "-20")
            };
            let source = substitute(
                include_str!("fixtures/unary_native.rils"),
                (name, method, op, expected),
            )
            .replace("__TYPE__", ty)
            .replace("__INPUT__", input);
            assert_success(&source);
        }
    }
}

#[test]
fn custom_output_generic_impls_and_inherent_precedence_agree() {
    for &contract in OPERATORS {
        assert_success(&substitute(
            include_str!("fixtures/unary_custom.rils"),
            contract,
        ));
    }
    assert_success(include_str!("fixtures/unary_identity.rils"));
}

#[test]
fn negation_preserves_float_sign_and_special_values() {
    for ty in ["f32", "f64"] {
        assert_success(&include_str!("fixtures/unary_float.rils").replace("__TYPE__", ty));
    }
}

fn assert_rejected(source: &str, expected: &str) {
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source)
        .err()
        .expect("invalid unary expression compiled")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(error.contains(expected), "{source}\n{error}");
    }
}

#[test]
fn missing_bounds_and_consumed_operands_are_rejected() {
    for &contract @ (name, method, op, _) in OPERATORS {
        assert_rejected(
            &substitute(include_str!("fixtures/unary_missing_bound.rils"), contract),
            name,
        );
        for expression in [
            format!("{op}value"),
            format!("value.{method}()"),
            format!("<Owned as core::ops::{name}>::{method}(value)"),
        ] {
            assert_rejected(
                &substitute(include_str!("fixtures/unary_moved.rils"), contract)
                    .replace("__EXPRESSION__", &expression),
                "moved",
            );
        }
    }
}

#[test]
fn invalid_native_instances_are_rejected() {
    for (ty, input, op, name) in [
        ("u8", "0", "-", "Neg"),
        ("u128", "0", "-", "Neg"),
        ("f64", "1.0", "!", "Not"),
        ("bool", "true", "-", "Neg"),
    ] {
        let source = include_str!("fixtures/unary_failure.rils")
            .replace("__TYPE__", ty)
            .replace("__INPUT__", input)
            .replace("__EXPRESSION__", &format!("{op}input"));
        assert_rejected(&source, name);
    }
}

#[test]
fn signed_minimum_overflow_agrees_for_all_call_forms() {
    for ty in &INTEGERS[..6] {
        for expression in [
            "-input",
            "input.neg()",
            "<Number as core::ops::Neg>::neg(input)",
        ] {
            let source = include_str!("fixtures/unary_failure.rils")
                .replace("__TYPE__", ty)
                .replace("__INPUT__", "Number::MIN")
                .replace("__EXPRESSION__", expression);
            let error = rils_runtime::eval_value(&source).unwrap_err().to_string();
            assert!(error.contains("integer overflow"), "{source}\n{error}");
            let compiled = compile(&source).unwrap_or_else(|error| panic!("{source}\n{error}"));
            let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
            for module in [compiled, loaded] {
                let error = module.execute_value().unwrap_err().to_string();
                assert!(error.contains("integer overflow"), "{source}\n{error}");
            }
        }
    }
}
