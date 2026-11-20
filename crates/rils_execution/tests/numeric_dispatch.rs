use rils_execution::{IntegerType, Type, Value, numeric, value::*};
use rils_frontend::ast::BinaryOp;
use std::rc::Rc;

fn representations<T: Copy + 'static>(raw: T, canonical: Value) -> Vec<Value> {
    use rils_value::{DynamicLayout, DynamicType, DynamicValue};
    fn dynamic(value: DynamicValue) -> Value {
        let descriptor = Rc::new(DynamicType::new(value.layout_handle()));
        Value::Dynamic(DynamicObject::new(descriptor, value).unwrap())
    }
    let ty = Type::of_value(&canonical).unwrap();
    let raw_native = NativeObject::new(
        Rc::new(NativeType::new::<T>(ty.clone()).with_copy::<T>()),
        raw,
    )
    .unwrap();
    let raw_dynamic = DynamicValue::from_rust(DynamicLayout::copy_of::<T>(ty), raw).unwrap();
    let Value::Native(wrapped) = canonical.clone() else {
        panic!("expected a canonical native number");
    };
    vec![
        canonical,
        raw_native.into(),
        dynamic(raw_dynamic),
        dynamic(wrapped.into_dynamic().map_err(|error| error.1).unwrap()),
    ]
}

#[test]
fn numeric_bridge_preserves_integer_storage_combinations_and_errors() {
    macro_rules! check {
        ($($rust:ty, $kind:ident, $make:ident;)*) => {$(
            for left in representations(20 as $rust, $make(20).into()) {
                for right in representations(3 as $rust, $make(3).into()) {
                    for (operator, expected) in [
                        (BinaryOp::Add, Value::from($make(23))),
                        (BinaryOp::Subtract, $make(17).into()),
                        (BinaryOp::Multiply, $make(60).into()),
                        (BinaryOp::Divide, $make(6).into()),
                        (BinaryOp::Remainder, $make(2).into()),
                        (BinaryOp::Less, native_bool(false).into()),
                        (BinaryOp::GreaterEqual, native_bool(true).into()),
                    ] {
                        assert_eq!(numeric::binary(left.clone(), operator, right.clone()).unwrap(), expected);
                        assert_eq!(numeric::integer_binary_typed(left.clone(), IntegerType::$kind, operator, right.clone()).unwrap(), expected);
                    }
                }
            }
            for left in representations(<$rust>::MAX, $make(<$rust>::MAX).into()) {
                for right in representations(1 as $rust, $make(1).into()) {
                    assert_eq!(numeric::integer_binary_typed(left.clone(), IntegerType::$kind, BinaryOp::Add, right).unwrap_err(), "integer overflow");
                }
                for right in representations(0 as $rust, $make(0).into()) {
                    for operator in [BinaryOp::Divide, BinaryOp::Remainder] {
                        assert_eq!(numeric::binary(left.clone(), operator, right.clone()).unwrap_err(), "division by zero");
                    }
                }
            }
        )*};
    }
    check! {
        i8, I8, native_i8; i16, I16, native_i16; i32, I32, native_i32;
        i64, I64, native_i64; i128, I128, native_i128; isize, Isize, native_isize;
        u8, U8, native_u8; u16, U16, native_u16; u32, U32, native_u32;
        u64, U64, native_u64; u128, U128, native_u128; usize, Usize, native_usize;
    }
}

#[test]
fn numeric_bridge_preserves_float_storage_combinations_and_special_values() {
    macro_rules! check {
        ($rust:ty, $make:ident) => {
            for left in representations(20 as $rust, $make(20.0).into()) {
                for right in representations(3 as $rust, $make(3.0).into()) {
                    for (operator, expected) in [
                        (BinaryOp::Add, Value::from($make(23.0))),
                        (BinaryOp::Subtract, $make(17.0).into()),
                        (BinaryOp::Multiply, $make(60.0).into()),
                        (BinaryOp::Divide, $make(20.0 / 3.0).into()),
                        (BinaryOp::Remainder, $make(2.0).into()),
                        (BinaryOp::Less, native_bool(false).into()),
                    ] {
                        assert_eq!(
                            numeric::binary(left.clone(), operator, right.clone()).unwrap(),
                            expected
                        );
                    }
                }
            }
            for left in representations(<$rust>::NAN, $make(<$rust>::NAN).into()) {
                for right in representations(1 as $rust, $make(1.0).into()) {
                    assert!(
                        numeric::binary(left.clone(), BinaryOp::Add, right.clone())
                            .unwrap()
                            .get_cloned::<$rust>()
                            .unwrap()
                            .is_nan()
                    );
                    assert!(
                        !numeric::binary(left.clone(), BinaryOp::Less, right)
                            .unwrap()
                            .get_cloned::<bool>()
                            .unwrap()
                    );
                }
            }
            for zero in [0.0, -0.0] {
                for right in representations(zero as $rust, $make(zero).into()) {
                    for operator in [BinaryOp::Divide, BinaryOp::Remainder] {
                        assert_eq!(
                            numeric::binary($make(1.0).into(), operator, right.clone())
                                .unwrap_err(),
                            "division by zero"
                        );
                    }
                }
            }
        };
    }
    check!(f32, native_f32);
    check!(f64, native_f64);
}

#[test]
fn numeric_bridge_rejects_wrong_types_and_keeps_storage_borrow_checks() {
    use rils_stdlib::stdlib::integer::Number;
    let add = |value| {
        numeric::integer_binary_typed(value, IntegerType::I32, BinaryOp::Add, native_i32(1).into())
    };
    for value in [
        Value::from(native_i64(1)),
        NativeObject::new(
            Rc::new(NativeType::new::<Number<i32>>(Type::named("Other"))),
            Number(1),
        )
        .unwrap()
        .into(),
        NativeObject::new(
            Rc::new(NativeType::new::<i64>(Type::Integer(IntegerType::I32))),
            1_i64,
        )
        .unwrap()
        .into(),
    ] {
        assert!(add(value).is_err());
    }
    let object = NativeObject::new(
        Rc::new(NativeType::new::<Number<i32>>(Type::Integer(
            IntegerType::I32,
        ))),
        Number(41),
    )
    .unwrap();
    assert!(!object.is_inline());
    object
        .with_mut::<Number<i32>, _>(|_| {
            assert!(
                add(object.clone().into())
                    .unwrap_err()
                    .contains("mutably accessed")
            );
        })
        .unwrap();
    assert_eq!(add(object.into()).unwrap(), Value::from(native_i32(42)));
}

fn negate(value: Value) -> Result<Value, String> {
    use rils_execution::runtime_builtins::{
        NativeOwnedContext, call_native_owned_symbol, native_owned_trait_symbol,
    };
    let ty = rils_execution::Type::of_value(&value).unwrap();
    let symbol = native_owned_trait_symbol(&ty, &rils_execution::Type::named("Neg"), "neg")
        .ok_or_else(|| format!("{ty} does not implement Neg"))?;
    call_native_owned_symbol(symbol, vec![value], &NativeOwnedContext::default()).unwrap()
}

#[test]
fn generated_signed_negation_and_division_keep_overflow_checks() {
    macro_rules! check {
        ($($rust:ty, $make:ident;)*) => {$(
            assert_eq!(negate($make(<$rust>::MIN).into()).unwrap_err(), "integer overflow");
            assert_eq!(negate($make(42).into()).unwrap().get_cloned::<$rust>().unwrap(), -42);
            for operator in [BinaryOp::Divide, BinaryOp::Remainder] {
                assert_eq!(numeric::binary($make(<$rust>::MIN).into(), operator, $make(-1).into()).unwrap_err(), "integer overflow");
                assert_eq!(numeric::binary($make(1).into(), operator, $make(0).into()).unwrap_err(), "division by zero");
            }
        )*};
    }
    check! { i8, native_i8; i16, native_i16; i32, native_i32; i64, native_i64; i128, native_i128; isize, native_isize; }
    for value in [
        Value::from(native_u8(0)),
        native_u16(0).into(),
        native_u32(0).into(),
        native_u64(0).into(),
        native_u128(0).into(),
        native_usize(0).into(),
    ] {
        assert!(negate(value).unwrap_err().contains("Neg"));
    }
}

#[test]
fn generated_float_operators_preserve_nan_infinity_and_signed_zero() {
    macro_rules! check {
        ($rust:ty, $make:ident) => {
            for operator in [BinaryOp::Divide, BinaryOp::Remainder] {
                for zero in [0.0, -0.0] {
                    assert_eq!(
                        numeric::binary($make(1.0).into(), operator, $make(zero).into())
                            .unwrap_err(),
                        "division by zero"
                    );
                }
            }
            assert!(
                numeric::binary(
                    $make(<$rust>::MAX).into(),
                    BinaryOp::Multiply,
                    $make(2.0).into()
                )
                .unwrap()
                .get_cloned::<$rust>()
                .unwrap()
                .is_infinite()
            );
            assert!(
                negate($make(0.0).into())
                    .unwrap()
                    .get_cloned::<$rust>()
                    .unwrap()
                    .is_sign_negative()
            );
            assert!(
                numeric::binary($make(<$rust>::NAN).into(), BinaryOp::Add, $make(1.0).into())
                    .unwrap()
                    .get_cloned::<$rust>()
                    .unwrap()
                    .is_nan()
            );
            for operator in [
                BinaryOp::Less,
                BinaryOp::Greater,
                BinaryOp::LessEqual,
                BinaryOp::GreaterEqual,
            ] {
                assert!(
                    !numeric::binary($make(<$rust>::NAN).into(), operator, $make(1.0).into())
                        .unwrap()
                        .get_cloned::<bool>()
                        .unwrap()
                );
            }
        };
    }
    check!(f32, native_f32);
    check!(f64, native_f64);
    assert!(numeric::binary(native_i32(1).into(), BinaryOp::Add, native_f32(1.0).into()).is_err());
}

#[test]
fn integer_conversion_preserves_full_range_rules_and_wide_values() {
    let cases = [
        (
            Value::from(native_i8(i8::MIN)),
            IntegerType::I128,
            Value::from(native_i128(i8::MIN as i128)),
        ),
        (
            native_u64(u64::MAX).into(),
            IntegerType::I128,
            native_i128(u64::MAX as i128).into(),
        ),
        (
            native_u128(u128::MAX).into(),
            IntegerType::U128,
            native_u128(u128::MAX).into(),
        ),
        (
            native_i128(i128::MIN).into(),
            IntegerType::I128,
            native_i128(i128::MIN).into(),
        ),
        (native_i8(1).into(), IntegerType::U64, native_u64(1).into()),
    ];
    for (source, target, expected) in cases {
        assert_eq!(numeric::cast_integer(source, target).unwrap(), expected);
    }
    for (source, target) in [
        (Value::from(native_i128(1)), IntegerType::I64),
        (native_u128(1).into(), IntegerType::I128),
        (native_u64(1).into(), IntegerType::I64),
    ] {
        assert!(
            numeric::cast_integer(source, target)
                .unwrap_err()
                .contains("full range")
        );
    }
    assert!(
        numeric::cast_integer(native_i8(-1).into(), IntegerType::U64)
            .unwrap_err()
            .contains("without losing information")
    );
    assert!(
        numeric::cast_integer(native_bool(true).into(), IntegerType::I32)
            .unwrap_err()
            .contains("expects an integer")
    );
}
