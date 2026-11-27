use super::scalar_frames::{function, generic};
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
            let ordinary = generic(&module);
            let value = |n| Value::from(crate::numeric::$native(n));
            let hi = <$ty>::MAX;
            let lo = <$ty>::MIN;
            let minus_one = (0 as $ty).wrapping_sub(1);
            for name in names {
                let fun = function(&module, name);
                let plan = fun.scalar_plan.as_ref().expect("typed integer function");
                let slots = plan.frame(&[value(1), value(2)]).unwrap();
                assert!(slots.len() <= (fun.register_count + fun.local_count) * size_of::<$ty>());
                assert!(plan.managed_registers.iter().all(|&index| index == scalar::NO_SLOT));
                for (a,b) in [(7,3), (0,0), (hi,1), (lo,minus_one), (hi,hi), (lo,hi)] {
                    let call = |image: &BytecodeModule| image.call_value(name, vec![value(a), value(b)]);
                    assert_eq!(call(&module), call(&ordinary), "{} {a} {name} {b}", stringify!($ty));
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
    let measure = compiled
        .functions
        .iter()
        .position(|f| f.name == "measure")
        .unwrap();
    for module in [
        compiled.clone(),
        BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap(),
        BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap(),
    ] {
        assert!(module.functions[measure].scalar_plan.is_some());
        let ordinary = generic(&module);
        let mut finished = false;
        for limit in 0..300 {
            let result = module.execute_value_with_limit(limit);
            assert_eq!(
                result,
                ordinary.execute_value_with_limit(limit),
                "budget {limit}"
            );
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
    assert!(function(&image, "boundary").scalar_plan.is_some());
    let ordinary = generic(&image);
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
        let actual = image.call_value("boundary", vec![arg.clone()]);
        assert_eq!(actual, ordinary.call_value("boundary", vec![arg]));
        if index < 2 {
            assert_eq!(actual.unwrap(), native(42));
        } else {
            assert!(actual.is_err());
        }
    }
}
