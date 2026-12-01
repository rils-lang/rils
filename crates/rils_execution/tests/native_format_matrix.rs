use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    formatting::format_arguments,
    value::{
        NativeObject, NativeType, ReferenceValue, native_instance,
        native_instance::NativeInstancePlace, record_codec::NativeRecordCodec,
        record_layout::RecordLayoutResolver, storage::TypedStorageContext,
    },
};
use rils_value::{DynamicLayout, DynamicObject, DynamicType, DynamicValue};

fn borrowed(value: Value) -> Value {
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
    slot.borrow_mut().initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, false)))
}

fn representations(make: impl Fn() -> Value) -> Vec<(&'static str, Value)> {
    let standalone = make();
    assert!(matches!(&standalone, Value::Native(_)));
    let ty = Type::of_value(&standalone).unwrap();
    let layout = RecordLayoutResolver::new(&[]).resolve(&ty).unwrap();
    let payload = NativeRecordCodec::new()
        .into_native(make(), layout.clone())
        .unwrap();
    let dynamic =
        Value::Dynamic(DynamicObject::new(Rc::new(DynamicType::new(layout)), payload).unwrap());
    let Value::Dynamic(tuple) = TypedStorageContext::new(&[], &[])
        .construct_tuple(&Type::Tuple(vec![ty]), vec![make()])
        .unwrap()
    else {
        panic!("tuple must use composed native storage");
    };
    let projected = Value::from_reference(Rc::new(
        NativeInstancePlace::new(tuple)
            .unwrap()
            .field("0")
            .unwrap()
            .borrow(false, None)
            .unwrap(),
    ));
    vec![
        ("standalone native", standalone),
        ("native slot reference", borrowed(make())),
        ("nested native reference", borrowed(borrowed(make()))),
        ("dynamic leaf", dynamic.clone()),
        ("dynamic slot reference", borrowed(dynamic)),
        ("dynamic field projection", projected.clone()),
        ("nested field reference", borrowed(projected)),
    ]
}

fn check_formats(make: impl Fn() -> Value, cases: &[(&str, String)]) {
    for (representation, value) in representations(make) {
        for (pattern, expected) in cases {
            let actual = format_arguments(pattern, std::slice::from_ref(&value));
            assert_eq!(
                actual.as_ref(),
                Ok(expected),
                "{representation}, type {}, pattern {pattern:?}",
                value.type_name()
            );
        }
    }
}

#[test]
fn every_integer_width_preserves_radix_prefix_sign_and_padding_across_storage() {
    macro_rules! check {
        ($rust:ty, $make:ident, [$($input:expr),+]) => {
            for number in [$($input),+] {
                let number: $rust = number;
                check_formats(
                    || rils_execution::value::$make(number).into(),
                    &[
                        ("{}", format!("{number}")),
                        ("{:?}", format!("{number:?}")),
                        ("{:+08}", format!("{number:+08}")),
                        ("{:b}", format!("{number:b}")),
                        ("{:#b}", format!("{number:#b}")),
                        ("{:o}", format!("{number:o}")),
                        ("{:#o}", format!("{number:#o}")),
                        ("{:x}", format!("{number:x}")),
                        ("{:#010x}", format!("{number:#010x}")),
                        ("{:X}", format!("{number:X}")),
                        ("{:#010X}", format!("{number:#010X}")),
                    ],
                );
            }
        };
    }
    check!(i8, native_i8, [0, 42, -42, i8::MIN, i8::MAX]);
    check!(i16, native_i16, [0, 42, -42, i16::MIN, i16::MAX]);
    check!(i32, native_i32, [0, 42, -42, i32::MIN, i32::MAX]);
    check!(i64, native_i64, [0, 42, -42, i64::MIN, i64::MAX]);
    check!(i128, native_i128, [0, 42, -42, i128::MIN, i128::MAX]);
    check!(isize, native_isize, [0, 42, -42, isize::MIN, isize::MAX]);
    check!(u8, native_u8, [0, 42, u8::MAX]);
    check!(u16, native_u16, [0, 42, u16::MAX]);
    check!(u32, native_u32, [0, 42, u32::MAX]);
    check!(u64, native_u64, [0, 42, u64::MAX]);
    check!(u128, native_u128, [0, 42, u128::MAX]);
    check!(usize, native_usize, [0, 42, usize::MAX]);
}

#[test]
fn floats_preserve_precision_exponents_and_debug_across_storage() {
    macro_rules! check {
        ($rust:ty, $make:ident) => {
            for number in [
                -1234.5,
                -0.0,
                0.0,
                1.0,
                1.23456,
                <$rust>::MIN_POSITIVE,
                <$rust>::MAX,
                <$rust>::INFINITY,
                <$rust>::NEG_INFINITY,
                <$rust>::NAN,
            ] {
                let number: $rust = number;
                check_formats(
                    || rils_execution::value::$make(number).into(),
                    &[
                        ("{}", format!("{number}")),
                        // Rils currently renders float Debug using Display semantics.
                        ("{:?}", format!("{number}")),
                        ("{:#?}", format!("{number}")),
                        ("{:.3}", format!("{number:.3}")),
                        ("{:e}", format!("{number:e}")),
                        ("{:.2e}", format!("{number:.2e}")),
                        ("{:.2E}", format!("{number:.2E}")),
                    ],
                );
            }
            check_formats(
                || rils_execution::value::$make(1.25).into(),
                &[("{:+08.2}", "+0001.25".into())],
            );
        };
    }
    check!(f32, native_f32);
    check!(f64, native_f64);
}

#[test]
fn text_precision_counts_characters_and_debug_escapes_without_moving_values() {
    let text = "é水🦋\n\"\\";
    check_formats(
        || rils_execution::value::native_string(text).into(),
        &[
            ("{}", text.into()),
            ("{:.0}", String::new()),
            ("{:.3}", "é水🦋".into()),
            ("{:>5.3}", "  é水🦋".into()),
            ("{:*^6.3}", "*é水🦋**".into()),
            ("{:?}", format!("{text:?}")),
            ("{:#?}", format!("{text:#?}")),
        ],
    );
    for character in ['é', '水', '🦋', '\n', '\t', '\'', '\\', '\0'] {
        check_formats(
            || rils_execution::value::native_char(character).into(),
            &[
                ("{}", character.to_string()),
                ("{:?}", format!("{character:?}")),
                ("{:#?}", format!("{character:#?}")),
            ],
        );
    }
}

#[test]
fn unsupported_format_kinds_fail_for_all_storage_representations() {
    for (make, patterns) in [
        (
            (|| rils_execution::value::native_i32(42).into()) as fn() -> Value,
            &["{:.2}", "{:e}"][..],
        ),
        (
            || rils_execution::value::native_f64(1.25).into(),
            &["{:x}", "{:b}"][..],
        ),
        (
            || rils_execution::value::native_string("42").into(),
            &["{:x}", "{:e}"][..],
        ),
        (
            || rils_execution::value::native_char('x').into(),
            &["{:.2}", "{:o}"][..],
        ),
    ] {
        for (representation, value) in representations(make) {
            for pattern in patterns {
                assert!(
                    format_arguments(pattern, std::slice::from_ref(&value)).is_err(),
                    "{representation}, type {}, pattern {pattern:?}",
                    value.type_name()
                );
            }
        }
    }
}

fn custom_representations<T: Clone + 'static>(
    descriptor: Rc<NativeType>,
    payload: T,
) -> Vec<(&'static str, Value)> {
    let ty = descriptor.rils_type().clone();
    let make = || Value::Native(NativeObject::new(descriptor.clone(), payload.clone()).unwrap());
    let mut codec = NativeRecordCodec::new();
    codec.register_native_type(descriptor.clone()).unwrap();
    let native = codec
        .into_native(make(), descriptor.layout_handle())
        .unwrap();
    let dynamic = native_instance::from_native(native, Rc::new(codec.clone())).unwrap();
    let native = codec
        .into_native(make(), descriptor.layout_handle())
        .unwrap();
    let tuple = DynamicValue::record(
        DynamicLayout::aggregate(
            Type::Tuple(vec![ty]),
            vec![("0".into(), descriptor.layout_handle())],
        )
        .unwrap(),
        vec![native],
    )
    .unwrap();
    let Value::Dynamic(tuple) = native_instance::from_native(tuple, Rc::new(codec)).unwrap() else {
        panic!("tuple must use composed native storage")
    };
    let projected = Value::from_reference(Rc::new(
        NativeInstancePlace::new(tuple)
            .unwrap()
            .field("0")
            .unwrap()
            .borrow(false, None)
            .unwrap(),
    ));
    vec![
        ("native", make()),
        ("native reference", borrowed(make())),
        ("nested native reference", borrowed(borrowed(make()))),
        ("dynamic", dynamic.clone()),
        ("dynamic reference", borrowed(dynamic)),
        ("projected field", projected.clone()),
        ("nested field reference", borrowed(projected)),
    ]
}

fn check_custom_display<T: Clone + PartialEq + 'static>(ty: Type, payload: T) {
    let calls = Rc::new(Cell::new(0));
    let observed = calls.clone();
    let expected = payload.clone();
    let descriptor = Rc::new(
        NativeType::new::<T>(ty)
            .register_method("Display::fmt", move |context| {
                context.receiver::<T, _>(|value| assert!(value == &expected))?;
                observed.set(observed.get() + 1);
                Ok(rils_execution::value::native_string("custom display").into())
            })
            .register_method("Clone::clone", |_| {
                panic!("formatting a custom descriptor must not clone its payload")
            }),
    );
    for (representation, value) in custom_representations(descriptor, payload) {
        let before = calls.get();
        assert_eq!(value.to_string(), "custom display", "{representation}");
        for pattern in ["{}", "{:?}", "{:.2?}", "{:#.2?}"] {
            assert_eq!(
                format_arguments(pattern, std::slice::from_ref(&value)),
                Ok("custom display".into()),
                "{representation}, pattern {pattern}",
            );
        }
        assert_eq!(calls.get(), before + 5, "{representation}");
    }
}

#[test]
fn custom_native_descriptors_keep_display_when_their_payload_matches_stdlib_storage() {
    check_custom_display(Type::named("CustomInteger"), 42_i32);
    check_custom_display(Type::named("CustomBoolean"), true);
    check_custom_display(Type::named("CustomCharacter"), 'x');
    check_custom_display(Type::named("CustomText"), "payload".to_owned());
}

#[test]
fn custom_native_display_remains_authoritative_for_a_shared_language_type() {
    check_custom_display(Type::I32, 42_i32);
}

#[test]
fn malformed_custom_display_results_use_the_same_placeholder_across_storage() {
    for callback_error in [false, true] {
        let calls = Rc::new(Cell::new(0));
        let observed = calls.clone();
        let descriptor = Rc::new(
            NativeType::new::<i32>(Type::named("MalformedDisplay"))
                .register_method("Display::fmt", move |context| {
                    assert_eq!(context.receiver::<i32, _>(|value| *value)?, 42);
                    observed.set(observed.get() + 1);
                    if callback_error {
                        Err("formatter callback rejected the value".into())
                    } else {
                        Ok(rils_execution::value::native_bool(true).into())
                    }
                })
                .register_method("Clone::clone", |_| {
                    panic!("malformed formatting must not clone its receiver")
                }),
        );
        for (representation, value) in custom_representations(descriptor, 42_i32) {
            let before = calls.get();
            assert_eq!(value.to_string(), "<MalformedDisplay>", "{representation}");
            for pattern in ["{}", "{:?}", "{:.2?}"] {
                assert_eq!(
                    format_arguments(pattern, std::slice::from_ref(&value)),
                    Ok("<MalformedDisplay>".into()),
                    "{representation}, pattern {pattern}, callback_error {callback_error}",
                );
            }
            assert_eq!(calls.get(), before + 4, "{representation}");
        }
    }
}

#[test]
fn custom_display_preserves_writer_errors_without_retrying_a_placeholder() {
    struct FailingWriter(usize);
    impl std::fmt::Write for FailingWriter {
        fn write_str(&mut self, _: &str) -> std::fmt::Result {
            self.0 += 1;
            Err(std::fmt::Error)
        }
    }
    let descriptor = Rc::new(
        NativeType::new::<i32>(Type::named("CustomWriter")).register_method("Display::fmt", |_| {
            Ok(rils_execution::value::native_string("custom display").into())
        }),
    );
    for (representation, value) in custom_representations(descriptor, 42_i32) {
        let mut writer = FailingWriter(0);
        assert_eq!(
            std::fmt::write(&mut writer, format_args!("{value}")),
            Err(std::fmt::Error),
            "{representation}",
        );
        assert_eq!(writer.0, 1, "{representation}");
    }
}

#[test]
fn composed_debug_keeps_custom_descriptors_through_child_visitors() {
    fn option(item: DynamicValue) -> DynamicValue {
        DynamicValue::some(DynamicLayout::option(item.layout_handle()).unwrap(), item).unwrap()
    }
    fn vector(item: DynamicValue) -> DynamicValue {
        DynamicValue::sequence(
            DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
                Type::Named {
                    name: "Vec".into(),
                    arguments: vec![item.descriptor().rils_type().clone()],
                },
                item.layout_handle(),
            ),
            vec![item],
        )
        .unwrap()
    }
    fn tuple(item: DynamicValue) -> DynamicValue {
        DynamicValue::record(
            DynamicLayout::aggregate(
                Type::Tuple(vec![item.descriptor().rils_type().clone()]),
                vec![("0".into(), item.layout_handle())],
            )
            .unwrap(),
            vec![item],
        )
        .unwrap()
    }

    fn record(item: DynamicValue) -> DynamicValue {
        DynamicValue::record(
            DynamicLayout::record(
                Type::named("Record"),
                vec![("item".into(), item.layout_handle())],
            )
            .unwrap(),
            vec![item],
        )
        .unwrap()
    }

    fn array(item: DynamicValue) -> DynamicValue {
        DynamicValue::record(
            DynamicLayout::array(item.layout_handle(), 1).unwrap(),
            vec![item],
        )
        .unwrap()
    }

    fn variant(item: DynamicValue) -> DynamicValue {
        let payload = tuple(item);
        DynamicValue::variant(
            DynamicLayout::named_variant(
                Type::named("Choice"),
                vec![("One".into(), payload.layout_handle())],
            )
            .unwrap(),
            0,
            payload,
        )
        .unwrap()
    }

    type Wrap = fn(DynamicValue) -> DynamicValue;
    for (wrap, expected) in [
        (option as Wrap, "Some(custom child)"),
        (vector, "[custom child]"),
        (tuple, "(custom child,)"),
        (record, "Record { item: custom child }"),
        (array, "[custom child]"),
        (variant, "Choice::One(custom child)"),
        (
            |item| option(vector(tuple(item))),
            "Some([(custom child,)])",
        ),
    ] {
        let calls = Rc::new(Cell::new(0));
        let observed = calls.clone();
        let descriptor = Rc::new(
            NativeType::new::<i32>(Type::named("CustomInteger"))
                .register_method("Display::fmt", move |context| {
                    assert_eq!(context.receiver::<i32, _>(|value| *value)?, 42);
                    observed.set(observed.get() + 1);
                    Ok(rils_execution::value::native_string("custom child").into())
                })
                .register_method("Clone::clone", |_| {
                    panic!("aggregate formatting must visit the borrowed child")
                }),
        );
        let mut codec = NativeRecordCodec::new();
        codec.register_native_type(descriptor.clone()).unwrap();
        let item = NativeObject::new(descriptor, 42_i32)
            .unwrap()
            .into_dynamic()
            .map_err(|error| error.1)
            .unwrap();
        let value = native_instance::from_native(wrap(item), Rc::new(codec)).unwrap();
        for value in [
            value.clone(),
            borrowed(value.clone()),
            borrowed(borrowed(value)),
        ] {
            let before = calls.get();
            assert_eq!(format!("{value:?}"), expected);
            for pattern in ["{:?}", "{:#?}"] {
                assert_eq!(
                    format_arguments(pattern, std::slice::from_ref(&value)),
                    Ok(expected.into()),
                    "pattern {pattern}",
                );
            }
            assert_eq!(calls.get(), before + 3);
        }
    }
}
