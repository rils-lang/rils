use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    IntegerType, Value,
    environment::StorageSlot,
    numeric::{execute_integer_intrinsic, execute_intrinsic},
    value::*,
};

fn reference(value: Value) -> Value {
    let mut slot = StorageSlot::uninitialized(false);
    slot.initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(
        Rc::new(RefCell::new(slot)),
        false,
    )))
}

fn check(symbol: &str, arguments: Vec<Value>, expected: Result<Value, &str>) {
    let expected = expected.map_err(str::to_owned);
    assert_eq!(
        execute_intrinsic(symbol, None, &arguments),
        expected,
        "{symbol}"
    );
    let Value::Native(receiver) = &arguments[0] else {
        panic!("expected a native numeric receiver");
    };
    assert_eq!(
        receiver.call(symbol, &arguments[1..]).unwrap(),
        expected,
        "{symbol}"
    );
    let mut arguments = arguments.into_iter();
    let mut borrowed = vec![reference(arguments.next().unwrap())];
    borrowed.extend(arguments);
    assert_eq!(
        execute_intrinsic(symbol, None, &borrowed),
        expected,
        "borrowed {symbol}"
    );
}

#[test]
fn integer_method_bodies_check_all_widths_and_both_dispatch_paths() {
    macro_rules! check_widths {
        ($($ty:ty, $make:ident;)*) => {$(
            check("core::integer::pow", vec![$make(3).into(), native_u32(3).into()], Ok($make(27).into()));
            check("core::integer::pow", vec![$make(<$ty>::MAX).into(), native_u32(2).into()], Err("integer overflow"));
            check("core::integer::abs", vec![$make(3).into()], Ok($make(3).into()));
            for (method, result) in [("div_euclid", 2), ("rem_euclid", 1)] {
                let symbol = format!("core::integer::{method}");
                check(&symbol, vec![$make(7).into(), $make(3).into()], Ok($make(result).into()));
                check(&symbol, vec![$make(1).into(), $make(0).into()], Err("division by zero"));
            }
        )*};
    }
    check_widths! {
        i8, native_i8; i16, native_i16; i32, native_i32; i64, native_i64;
        i128, native_i128; isize, native_isize;
        u8, native_u8; u16, native_u16; u32, native_u32; u64, native_u64;
        u128, native_u128; usize, native_usize;
    }
    macro_rules! check_signed {
        ($($ty:ty, $make:ident;)*) => {$(
            check("core::integer::abs", vec![$make(<$ty>::MIN).into()], Err("integer overflow"));
            check("core::integer::abs", vec![$make(-3).into()], Ok($make(3).into()));
            for method in ["div_euclid", "rem_euclid"] {
                check(&format!("core::integer::{method}"), vec![$make(<$ty>::MIN).into(), $make(-1).into()], Err("integer overflow"));
            }
        )*};
    }
    check_signed! {
        i8, native_i8; i16, native_i16; i32, native_i32; i64, native_i64;
        i128, native_i128; isize, native_isize;
    }
}

#[test]
fn float_clamp_body_preserves_bounds_nan_and_infinity() {
    macro_rules! check_float {
        ($ty:ty, $make:ident) => {
            for (value, minimum, maximum, result) in [
                (3.0, 0.0, 2.0, 2.0),
                (-3.0, 0.0, 2.0, 0.0),
                (1.0, 0.0, 2.0, 1.0),
                (1.0, 1.0, 1.0, 1.0),
                (
                    <$ty>::INFINITY,
                    <$ty>::NEG_INFINITY,
                    <$ty>::INFINITY,
                    <$ty>::INFINITY,
                ),
            ] {
                check(
                    "core::float::clamp",
                    vec![
                        $make(value).into(),
                        $make(minimum).into(),
                        $make(maximum).into(),
                    ],
                    Ok($make(result).into()),
                );
            }
            for (minimum, maximum) in [(2.0, 1.0), (<$ty>::NAN, 1.0), (0.0, <$ty>::NAN)] {
                check(
                    "core::float::clamp",
                    vec![
                        $make(0.0).into(),
                        $make(minimum).into(),
                        $make(maximum).into(),
                    ],
                    Err("float clamp requires non-NaN bounds with min <= max"),
                );
            }
            let value = execute_intrinsic(
                "core::float::clamp",
                None,
                &[
                    $make(<$ty>::NAN).into(),
                    $make(0.0).into(),
                    $make(1.0).into(),
                ],
            )
            .unwrap();
            assert!(value.get_cloned::<$ty>().unwrap().is_nan());
        };
    }
    check_float!(f32, native_f32);
    check_float!(f64, native_f64);
}

#[test]
fn associated_intrinsics_require_a_target_before_reading_arguments() {
    for declaration in rils_builtins::INTEGER_INTRINSICS
        .iter()
        .filter(|declaration| declaration.kind == rils_builtins::IntrinsicKind::AssociatedFunction)
    {
        for arguments in [vec![], vec![native_i32(1).into()]] {
            assert!(
                execute_integer_intrinsic(declaration.symbol, None, &arguments)
                    .unwrap_err()
                    .contains("missing its target type")
            );
        }
    }
    for target in IntegerType::ALL {
        assert!(
            execute_integer_intrinsic("core::integer::try_from", Some(target), &[])
                .unwrap_err()
                .contains("expects 1 arguments")
        );
    }
}

#[test]
fn intrinsic_dispatch_does_not_reinterpret_foreign_or_unknown_symbols() {
    for symbol in ["core::float::abs", "core::integer::unknown"] {
        assert!(
            execute_integer_intrinsic(symbol, None, &[native_i32(1).into()]).is_err(),
            "{symbol}"
        );
    }
    assert!(
        execute_integer_intrinsic(
            native_ops::EQUAL,
            None,
            &[native_i32(1).into(), native_i32(1).into()],
        )
        .is_err()
    );
    for (symbol, arguments) in [
        ("core::integer::pow", vec![native_i32(2).into()]),
        (
            "core::integer::abs",
            vec![native_i32(2).into(), native_i32(1).into()],
        ),
        ("core::float::clamp", vec![native_f64(2.0).into()]),
    ] {
        assert!(
            execute_intrinsic(symbol, None, &arguments)
                .unwrap_err()
                .contains("expects"),
            "{symbol}"
        );
    }
}
