use rils_bytecode::{BytecodeModule, compile};

#[test]
fn native_add_has_one_contract_for_operator_method_and_ufcs() {
    assert_success(include_str!("fixtures/arithmetic_native_add.rils"));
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
        assert_eq!(value.get_cloned::<bool>(), Ok(true));
    }
}

const TYPES: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32",
    "f64",
];
const OPERATORS: &[(&str, &str, &str, &str)] = &[
    ("Add", "add", "+", "23"),
    ("Sub", "sub", "-", "17"),
    ("Mul", "mul", "*", "60"),
    ("Div", "div", "/", "6"),
    ("Rem", "rem", "%", "2"),
];

#[test]
fn numeric_trait_calls_match_operators_for_every_primitive() {
    for ty in TYPES {
        let mut source =
            include_str!("fixtures/arithmetic_native_matrix.rils").replace("__TYPE__", ty);
        for (placeholder, value) in [
            ("__TWENTY__", "20"),
            ("__THREE__", "3"),
            ("__ADD__", "23"),
            ("__SUB__", "17"),
            ("__MUL__", "60"),
            ("__REM__", "2"),
        ] {
            let literal = if ty.starts_with('f') {
                format!("{value}.0{ty}")
            } else {
                format!("{value}{ty}")
            };
            source = source.replace(placeholder, &literal);
        }
        assert_success(&source);
    }
}

#[test]
fn custom_rhs_output_generics_and_inherent_precedence_match_all_backends() {
    for (trait_name, method, operator, expected) in OPERATORS {
        let source = include_str!("fixtures/arithmetic_custom.rils")
            .replace("__TRAIT__", trait_name)
            .replace("__METHOD__", method)
            .replace("__OP__", operator)
            .replace("__EXPECTED__", expected);
        assert_success(&source);
    }
}

#[test]
fn strings_use_consuming_add_implementation() {
    assert_success(include_str!("fixtures/arithmetic_string.rils"));
}

#[test]
fn explicit_float_arithmetic_preserves_ieee_values() {
    for ty in ["f32", "f64"] {
        assert_success(
            &include_str!("fixtures/arithmetic_float_special.rils").replace("__TYPE__", ty),
        );
    }
}

#[test]
fn bounded_generic_impl_resolves_self_parameters_and_associated_output() {
    for (trait_name, method, operator, expected) in OPERATORS {
        let source = include_str!("fixtures/arithmetic_bounded_impl.rils")
            .replace("__TRAIT__", trait_name)
            .replace("__METHOD__", method)
            .replace("__OP__", operator)
            .replace("__EXPECTED__", expected);
        assert_success(&source);
    }
}

fn assert_rejected(source: &str, message: &str) {
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source)
        .err()
        .expect("invalid arithmetic must be rejected")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(error.contains(message), "{source}\n{error}");
    }
}

#[test]
fn arithmetic_preserves_move_and_type_constraints() {
    for expression in [
        "left + right",
        "left.add(right)",
        "<string as core::ops::Add<&str>>::add(left, right)",
    ] {
        let source =
            include_str!("fixtures/arithmetic_moved.rils").replace("__EXPRESSION__", expression);
        assert_rejected(&source, "moved");
    }
    for (trait_name, method, op, _) in OPERATORS {
        for expression in [
            format!("a {op} b"),
            format!("a.{method}(b)"),
            format!("<i32 as core::ops::{trait_name}>::{method}(a, b)"),
        ] {
            let source = include_str!("fixtures/arithmetic_mixed.rils")
                .replace("__EXPRESSION__", &expression);
            assert_rejected(&source, "i32");
        }
        let source = include_str!("fixtures/arithmetic_missing_bound.rils").replace("__OP__", op);
        assert_rejected(&source, trait_name);
    }
}

fn assert_failure(source: &str, expected: &str) {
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
fn checked_arithmetic_errors_match_operators_methods_and_ufcs() {
    for ty in TYPES {
        let integer = !ty.starts_with('f');
        for (trait_name, method, op, _) in OPERATORS {
            let mut cases = Vec::new();
            if matches!(*op, "/" | "%") {
                cases.push(("1", "0", "division by zero"));
                if ty.starts_with('i') {
                    cases.push(("Number::MIN", "-1", "integer overflow"));
                }
            } else if integer {
                cases.push(match *op {
                    "+" => ("Number::MAX", "1", "integer overflow"),
                    "-" => ("Number::MIN", "1", "integer overflow"),
                    "*" => ("Number::MAX", "2", "integer overflow"),
                    _ => unreachable!(),
                });
            }
            for (left, right, error) in cases {
                let left = if integer {
                    left.to_owned()
                } else {
                    format!("{left}.0{ty}")
                };
                let right = if integer {
                    right.to_owned()
                } else {
                    format!("{right}.0{ty}")
                };
                for expression in [
                    format!("a {op} b"),
                    format!("a.{method}(b)"),
                    format!("<Number as core::ops::{trait_name}>::{method}(a, b)"),
                ] {
                    let source = include_str!("fixtures/arithmetic_failure.rils")
                        .replace("__TYPE__", ty)
                        .replace("__LEFT__", &left)
                        .replace("__RIGHT__", &right)
                        .replace("Number::", &format!("{ty}::"))
                        .replace("__EXPRESSION__", &expression);
                    assert_failure(&source, error);
                }
            }
        }
    }
}

const INT_TYPES: &[(&str, u32)] = &[
    ("i8", 8),
    ("i16", 16),
    ("i32", 32),
    ("i64", 64),
    ("i128", 128),
    ("isize", usize::BITS),
    ("u8", 8),
    ("u16", 16),
    ("u32", 32),
    ("u64", 64),
    ("u128", 128),
    ("usize", usize::BITS),
];

#[test]
fn bitwise_and_shift_matrix_matches_across_all_integer_widths_and_bool() {
    assert_success(include_str!("fixtures/bitwise_matrix.rils"));
    for (ty, bits) in INT_TYPES {
        let max_shift = bits - 1;
        let source = format!(
            "let a: {ty} = 12{ty}; \
             let b: {ty} = 10{ty}; \
             assert!((a & b) == 8{ty}); \
             assert!((a | b) == 14{ty}); \
             assert!((a ^ b) == 6{ty}); \
             assert!((1{ty} << 3) == 8{ty}); \
             assert!((16{ty} >> 2) == 4{ty}); \
             assert!((0{ty} << {max_shift}u32) == 0{ty}); \
             assert!((0{ty} >> {max_shift}u32) == 0{ty}); \
             true"
        );
        assert_success(&source);
    }
}

#[test]
fn bitwise_shift_overflow_fails_consistently_across_all_integer_widths() {
    for (ty, bits) in INT_TYPES {
        for (trait_name, method, op) in [("Shl", "shl", "<<"), ("Shr", "shr", ">>")] {
            for expr in [
                format!("a {op} s"),
                format!("a.{method}(s)"),
                format!("<{ty} as core::ops::{trait_name}<u32>>::{method}(a, s)"),
            ] {
                let source = format!("let a: {ty} = 1{ty}; let s: u32 = {bits}u32; {expr}");
                assert_failure(&source, "integer overflow");
            }
        }
    }
}

#[test]
fn bitwise_operators_reject_floats_and_mismatched_shift_rhs() {
    for source in [
        "1.5f64 & 2.5f64",
        "1.5f32 | 2.5f32",
        "1.5f64 ^ 2.5f64",
        "1.5f64 << 1u32",
        "1.5f64 >> 1u32",
        "1u64 << 2i32",
        "1u64 >> 2u64",
        "true << 1u32",
        "true >> 1u32",
    ] {
        assert!(
            rils_runtime::eval_value(source).is_err(),
            "interpreter should reject `{source}`"
        );
        let compiled = compile(source)
            .err()
            .expect("compiler must reject invalid bitwise expression")
            .to_string();
        assert!(compiled.contains("cannot combine"), "{source}\n{compiled}");
    }
}
