use rils_bytecode::{BytecodeModule, compile};

#[test]
fn declaration_generated_numbers_match_all_backends() {
    let source = include_str!("fixtures/numeric_dispatch.rils");
    assert_eq!(
        rils_runtime::eval_value(source)
            .unwrap()
            .get_cloned::<i32>()
            .unwrap(),
        42
    );
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for module in [module, loaded] {
        assert_eq!(
            module.execute_value().unwrap().get_cloned::<i32>().unwrap(),
            42
        );
    }
}

#[test]
fn generated_numeric_failures_match_all_backends() {
    for (source, message) in [
        (
            include_str!("fixtures/numeric_overflow.rils"),
            "integer overflow",
        ),
        (
            include_str!("fixtures/numeric_negate_overflow.rils"),
            "integer overflow",
        ),
        (
            include_str!("fixtures/numeric_float_zero.rils"),
            "division by zero",
        ),
    ] {
        assert!(
            rils_runtime::eval_value(source)
                .unwrap_err()
                .to_string()
                .contains(message)
        );
        let module = compile(source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for module in [module, loaded] {
            assert!(
                module
                    .execute_value()
                    .unwrap_err()
                    .to_string()
                    .contains(message)
            );
        }
    }
}

fn inherent_source(ty: &str, value: &str, call: &str) -> String {
    include_str!("fixtures/numeric_inherent_method.rils")
        .replace("__TYPE__", ty)
        .replace("__VALUE__", value)
        .replace("__CALL__", call)
        .replace("Number::", &format!("{ty}::"))
}

fn assert_inherent_error(source: &str, expected: &str) {
    let error = rils_runtime::eval_value(source).unwrap_err().to_string();
    assert!(error.contains(expected), "{source}\n{error}");
    let module = compile(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for module in [module, loaded] {
        let error = module.execute_value().unwrap_err().to_string();
        assert!(error.contains(expected), "{source}\n{error}");
    }
}

#[test]
fn inherent_numeric_checks_match_interpreter_vm_and_loaded_bytecode() {
    for ty in rils_execution::IntegerType::ALL {
        let ty = ty.to_string();
        let mut failures = vec![
            ("Number::MAX", "value.pow(2u32)", "integer overflow"),
            ("1", "value.div_euclid(0)", "division by zero"),
            ("1", "value.rem_euclid(0)", "division by zero"),
        ];
        if ty.starts_with('i') {
            failures.extend([
                ("Number::MIN", "value.abs()", "integer overflow"),
                ("Number::MIN", "value.div_euclid(-1)", "integer overflow"),
                ("Number::MIN", "value.rem_euclid(-1)", "integer overflow"),
            ]);
        }
        for (value, call, message) in failures {
            assert_inherent_error(&inherent_source(&ty, value, call), message);
        }
        let source = inherent_source(
            &ty,
            "3",
            "value.pow(3u32) == 27 && value.abs() == 3 && value.div_euclid(2) == 1 && value.rem_euclid(2) == 1",
        );
        assert!(
            rils_runtime::eval_value(&source)
                .unwrap()
                .get_cloned::<bool>()
                .unwrap()
        );
        let module = compile(&source).unwrap();
        let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
        for module in [module, loaded] {
            assert!(
                module
                    .execute_value()
                    .unwrap()
                    .get_cloned::<bool>()
                    .unwrap()
            );
        }
    }
    for ty in ["f32", "f64"] {
        for bounds in ["2.0, 1.0", "Number::NAN, 1.0", "0.0, Number::NAN"] {
            let source = inherent_source(ty, "0.0", &format!("value.clamp({bounds})"));
            assert_inherent_error(
                &source,
                "float clamp requires non-NaN bounds with min <= max",
            );
        }
    }
}
