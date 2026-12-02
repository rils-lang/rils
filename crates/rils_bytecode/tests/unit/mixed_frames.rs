use super::*;

const FAMILY: &str = include_str!("../fixtures/integer_frame_family.rils");

#[test]
fn all_integer_slots_preserve_checked_results_and_use_the_declared_width() {
    let names = [
        "add", "sub", "mul", "div", "rem", "eq", "ne", "lt", "le", "gt", "ge",
    ];
    macro_rules! check_family {
        ($(($variant:ident, $ty:ty, $native:ident)),*) => { $({
            let module = compile(&FAMILY.replace("i32", stringify!($ty))).unwrap();
            let linked = module.link_standard().unwrap();
            let value = |n| Value::from(crate::numeric::$native(n));
            let hi = <$ty>::MAX;
            let lo = <$ty>::MIN;
            let minus_one = (0 as $ty).wrapping_sub(1);
            for name in names {
                let handle = linked.function_handle(name).unwrap();
                let plan = linked.frame_plan(handle).unwrap();
                assert_eq!(plan.drop_flag_words, 0, "{} {name}", stringify!($ty));
                assert_eq!(plan.borrow_header_count, 0, "{} {name}", stringify!($ty));
                let mut vm = linked.instantiate().unwrap();
                for (a, b) in [(7, 3), (0, 0), (hi, 1), (lo, minus_one), (hi, hi), (lo, hi)] {
                    let actual = vm.call_handle_value(handle, vec![value(a), value(b)]);
                    let expected = match name {
                        "add" => a.checked_add(b).map(value),
                        "sub" => a.checked_sub(b).map(value),
                        "mul" => a.checked_mul(b).map(value),
                        "div" => a.checked_div(b).map(value),
                        "rem" => a.checked_rem(b).map(value),
                        "eq" => Some(Value::from(crate::value::native_bool(a == b))),
                        "ne" => Some(Value::from(crate::value::native_bool(a != b))),
                        "lt" => Some(Value::from(crate::value::native_bool(a < b))),
                        "le" => Some(Value::from(crate::value::native_bool(a <= b))),
                        "gt" => Some(Value::from(crate::value::native_bool(a > b))),
                        "ge" => Some(Value::from(crate::value::native_bool(a >= b))),
                        _ => unreachable!(),
                    };
                    match expected {
                        Some(v) => assert_eq!(actual.unwrap(), v, "{} {a} {name} {b}", stringify!($ty)),
                        None => assert!(actual.is_err(), "{} {a} {name} {b}", stringify!($ty)),
                    }
                }
            }
        })* };
    }
    rils_stdlib::with_integer_primitives!(check_family);
}

#[test]
fn mixed_storage_preserves_aliased_writes_pattern_bindings_iteration_and_early_returns() {
    let source = include_str!("../fixtures/mixed_frames.rils");
    let expected = Value::from(crate::numeric::native_u16(28));
    assert_eq!(crate::eval(source).unwrap(), expected);
    let compiled = compile(source).unwrap();
    for module in [
        compiled.clone(),
        BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap(),
        BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap(),
    ] {
        let mut finished = false;
        for limit in 0..300 {
            let result = module.execute_value_with_limit(limit);
            if let Ok(value) = result {
                assert_eq!(value, expected);
                finished = true;
                break;
            }
        }
        assert!(finished);
        let wide = module
            .call_value("wide", vec![crate::numeric::native_u8(4).into()])
            .unwrap();
        assert_eq!(wide, Value::from(crate::numeric::native_u128(u128::MAX)));
    }
}

#[test]
fn managed_integer_inputs_keep_custom_host_payload_conversion_and_errors() {
    let source = include_str!("../fixtures/mixed_frames.rils");
    let image = compile(source).unwrap();
    let integer = Type::Integer(IntegerType::I32);
    let native = |n| Value::from(crate::numeric::native_i32(n));
    let host_i32 =
        Rc::new(crate::value::NativeType::new::<i32>(integer.clone()).with_copy::<i32>());
    let host_u8 = Rc::new(crate::value::NativeType::new::<u8>(integer).with_copy::<u8>());
    let inputs = [
        native(41),
        Value::from(crate::value::NativeObject::new(host_i32, 41i32).unwrap()),
        Value::from(crate::value::NativeObject::new(host_u8, 41u8).unwrap()),
        crate::value::native_bool(true).into(),
    ];
    for (index, arg) in inputs.into_iter().enumerate() {
        let actual = image.call_value("boundary", vec![arg]);
        if index < 2 {
            assert_eq!(actual.unwrap(), native(42));
        } else {
            assert!(actual.is_err());
        }
    }
}
