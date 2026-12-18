use rils_execution::{FloatType, Value, numeric::execute_intrinsic};

#[test]
fn float_family_uses_rust_methods_for_both_widths() {
    for (value, expected, target) in [
        (
            Value::from(rils_execution::value::native_f32(-3.5)),
            Value::from(rils_execution::value::native_f32(3.5)),
            FloatType::F32,
        ),
        (
            Value::from(rils_execution::value::native_f64(-3.5)),
            Value::from(rils_execution::value::native_f64(3.5)),
            FloatType::F64,
        ),
    ] {
        assert_eq!(
            execute_intrinsic("core::float::abs", None, &[value]),
            Ok(expected)
        );
        let nan = declared_constant(target.name(), "NAN");
        assert!(matches!(&nan, Value::Native(_)));
        assert!(
            nan.get_cloned::<f32>().ok().is_some_and(f32::is_nan)
                || nan.get_cloned::<f64>().ok().is_some_and(f64::is_nan)
        );
    }
    assert_eq!(
        execute_intrinsic(
            "core::float::clamp",
            None,
            &[
                Value::from(rils_execution::value::native_f32(1.0)),
                Value::from(rils_execution::value::native_f32(f32::NAN)),
                Value::from(rils_execution::value::native_f32(2.0))
            ]
        ),
        Err("float clamp requires non-NaN bounds with min <= max".into()),
    );
}

#[test]
fn every_float_method_and_constant_has_a_native_binding() {
    for method in rils_builtins::FLOAT_INTRINSICS {
        for receiver in [
            Value::from(rils_execution::value::native_f32(1.5)),
            Value::from(rils_execution::value::native_f64(1.5)),
        ] {
            let mut arguments = vec![receiver.clone()];
            for parameter in method.signature.parameters {
                arguments.push(match parameter {
                    rils_builtins::TypePattern::Named { path: "i32", .. } => {
                        Value::from(rils_execution::value::native_i32(2))
                    }
                    _ => receiver.clone(),
                });
            }
            let result = execute_intrinsic(method.symbol, None, &arguments);
            assert!(result.is_ok(), "{}: {result:?}", method.name);
        }
    }
    for target in [FloatType::F32, FloatType::F64] {
        for constant in rils_builtins::builtin(target.name())
            .unwrap()
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Constant)
        {
            let value = declared_constant(target.name(), constant.name);
            assert!(matches!(&value, Value::Native(_)));
            assert!(match target {
                FloatType::F32 => value.get_cloned::<f32>().ok().is_some(),
                FloatType::F64 => value.get_cloned::<f64>().ok().is_some(),
            });
        }
    }
    assert!(
        execute_intrinsic(
            "core::float::copysign",
            None,
            &[
                Value::from(rils_execution::value::native_f32(1.0)),
                Value::from(rils_execution::value::native_f64(2.0))
            ]
        )
        .is_err()
    );
}

#[test]
fn native_float_values_preserve_bits_and_support_intrinsics() {
    let negative_zero = Value::from(rils_execution::value::native_f32(-0.0));
    assert!(matches!(negative_zero, Value::Native(_)));
    assert_eq!(
        negative_zero.get_cloned::<f32>().unwrap().to_bits(),
        (-0.0f32).to_bits()
    );
    let negative_zero = Value::from(rils_execution::value::native_f64(-0.0));
    assert!(matches!(negative_zero, Value::Native(_)));
    assert_eq!(
        negative_zero.get_cloned::<f64>().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );

    assert_eq!(
        execute_intrinsic(
            "core::float::abs",
            None,
            &[Value::from(rils_execution::value::native_f32(-3.5))]
        ),
        Ok(Value::from(rils_execution::value::native_f32(3.5)))
    );
    assert_eq!(
        execute_intrinsic(
            "core::float::abs",
            None,
            &[Value::from(rils_execution::value::native_f64(-3.5))]
        ),
        Ok(Value::from(rils_execution::value::native_f64(3.5)))
    );
}

fn declared_constant(owner: &str, name: &str) -> Value {
    let member = rils_builtins::builtin_member(owner, name).unwrap();
    rils_execution::runtime_builtins::call_native_owned_symbol(
        member.native_symbol.unwrap(),
        Vec::new(),
        &Default::default(),
    )
    .unwrap()
    .unwrap()
}
