use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rils_execution::{
    FloatType, IntegerType, Type, Value,
    environment::StorageSlot,
    runtime_builtins::call_native_symbol,
    value::{
        NativeObject, NativeType, ReferenceValue, equality::borrowed_equal,
        record_codec::NativeRecordCodec, record_layout::RecordLayoutResolver,
    },
};
use rils_stdlib::stdlib::string::String as NativeString;
use rils_value::{DynamicLayout, DynamicObject, DynamicPathStep, DynamicType, DynamicValue};

fn value(payload: DynamicValue) -> Value {
    Value::Dynamic(
        DynamicObject::new(Rc::new(DynamicType::new(payload.layout_handle())), payload).unwrap(),
    )
}

fn native(input: Value, ty: &Type) -> Value {
    let layout = RecordLayoutResolver::new(&[]).resolve(ty).unwrap();
    value(NativeRecordCodec::new().into_native(input, layout).unwrap())
}

fn some(input: Value, ty: &Type) -> Value {
    native(
        rils_execution::value::storage::TypedStorageContext::new(&[], &[])
            .construct_option(&Type::Option(Box::new(ty.clone())), Some(input))
            .unwrap(),
        &Type::Option(Box::new(ty.clone())),
    )
}

fn reference(input: Value, mutable: bool) -> (Value, Rc<RefCell<StorageSlot>>) {
    let mut slot = StorageSlot::uninitialized(mutable);
    slot.initialize(input);
    let slot = Rc::new(RefCell::new(slot));
    (
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), mutable))),
        slot,
    )
}

#[test]
fn every_scalar_compares_directly_and_inside_native_sums() {
    for (left, equal, different, ty) in [
        (
            Value::from(rils_execution::value::native_unit()),
            Value::from(rils_execution::value::native_unit()),
            None,
            Type::Unit,
        ),
        (
            Value::from(rils_execution::value::native_bool(true)),
            Value::from(rils_execution::value::native_bool(true)),
            Some(Value::from(rils_execution::value::native_bool(false))),
            Type::Bool,
        ),
        (
            Value::from(rils_execution::value::native_i8(-7)),
            Value::from(rils_execution::value::native_i8(-7)),
            Some(Value::from(rils_execution::value::native_i8(8))),
            Type::Integer(IntegerType::I8),
        ),
        (
            Value::from(rils_execution::value::native_i16(-7)),
            Value::from(rils_execution::value::native_i16(-7)),
            Some(Value::from(rils_execution::value::native_i16(8))),
            Type::Integer(IntegerType::I16),
        ),
        (
            Value::from(rils_execution::value::native_i32(-7)),
            Value::from(rils_execution::value::native_i32(-7)),
            Some(Value::from(rils_execution::value::native_i32(8))),
            Type::I32,
        ),
        (
            Value::from(rils_execution::value::native_i64(-7)),
            Value::from(rils_execution::value::native_i64(-7)),
            Some(Value::from(rils_execution::value::native_i64(8))),
            Type::Integer(IntegerType::I64),
        ),
        (
            Value::from(rils_execution::value::native_i128(-7)),
            Value::from(rils_execution::value::native_i128(-7)),
            Some(Value::from(rils_execution::value::native_i128(8))),
            Type::Integer(IntegerType::I128),
        ),
        (
            Value::from(rils_execution::value::native_isize(-7)),
            Value::from(rils_execution::value::native_isize(-7)),
            Some(Value::from(rils_execution::value::native_isize(8))),
            Type::Integer(IntegerType::Isize),
        ),
        (
            Value::from(rils_execution::value::native_u8(7)),
            Value::from(rils_execution::value::native_u8(7)),
            Some(Value::from(rils_execution::value::native_u8(8))),
            Type::Integer(IntegerType::U8),
        ),
        (
            Value::from(rils_execution::value::native_u16(7)),
            Value::from(rils_execution::value::native_u16(7)),
            Some(Value::from(rils_execution::value::native_u16(8))),
            Type::Integer(IntegerType::U16),
        ),
        (
            Value::from(rils_execution::value::native_u32(7)),
            Value::from(rils_execution::value::native_u32(7)),
            Some(Value::from(rils_execution::value::native_u32(8))),
            Type::Integer(IntegerType::U32),
        ),
        (
            Value::from(rils_execution::value::native_u64(7)),
            Value::from(rils_execution::value::native_u64(7)),
            Some(Value::from(rils_execution::value::native_u64(8))),
            Type::Integer(IntegerType::U64),
        ),
        (
            Value::from(rils_execution::value::native_u128(7)),
            Value::from(rils_execution::value::native_u128(7)),
            Some(Value::from(rils_execution::value::native_u128(8))),
            Type::Integer(IntegerType::U128),
        ),
        (
            Value::from(rils_execution::value::native_usize(7)),
            Value::from(rils_execution::value::native_usize(7)),
            Some(Value::from(rils_execution::value::native_usize(8))),
            Type::USIZE,
        ),
        (
            Value::from(rils_execution::value::native_f32(1.5)),
            Value::from(rils_execution::value::native_f32(1.5)),
            Some(Value::from(rils_execution::value::native_f32(2.0))),
            Type::Float(FloatType::F32),
        ),
        (
            Value::from(rils_execution::value::native_f64(1.5)),
            Value::from(rils_execution::value::native_f64(1.5)),
            Some(Value::from(rils_execution::value::native_f64(2.0))),
            Type::F64,
        ),
        (
            Value::from(rils_execution::value::native_char('x')),
            Value::from(rils_execution::value::native_char('x')),
            Some(Value::from(rils_execution::value::native_char('y'))),
            Type::Char,
        ),
        (
            Value::from(rils_execution::value::native_string("same")),
            Value::from(rils_execution::value::native_string("same")),
            Some(Value::from(rils_execution::value::native_string(
                "different",
            ))),
            Type::String,
        ),
    ] {
        assert_eq!(left.try_equal(&equal), Ok(true), "standalone {ty}");
        assert_eq!(
            native(left.clone(), &ty).try_equal(&equal),
            Ok(true),
            "{ty}"
        );
        assert_eq!(
            some(left.clone_owned().unwrap(), &ty).try_equal(&some(equal, &ty)),
            Ok(true),
            "Option<{ty}>"
        );
        if let Some(different) = different {
            assert_eq!(left.try_equal(&different), Ok(false), "standalone {ty}");
            assert_eq!(
                some(left, &ty).try_equal(&some(different, &ty)),
                Ok(false),
                "Option<{ty}>"
            );
        }
    }
}

#[test]
fn native_descriptor_equality_propagates_errors_and_checks_return_type() {
    let ty = Type::named("CustomEquality");
    let make = |descriptor: NativeType| {
        Value::Native(NativeObject::new(Rc::new(descriptor), 7u8).unwrap())
    };
    let failed = make(
        NativeType::new::<u8>(ty.clone())
            .register_method("PartialEq::eq", |_| Err("equality failed".into())),
    );
    assert_eq!(failed.try_equal(&failed), Err("equality failed".into()));
    assert_ne!(failed, failed);

    let invalid = make(
        NativeType::new::<u8>(ty.clone()).register_method("PartialEq::eq", |_| {
            Ok(Value::from(rils_execution::value::native_unit()))
        }),
    );
    assert_eq!(
        invalid.try_equal(&invalid),
        Err("native equality must return bool".into())
    );

    let missing = make(NativeType::new::<u8>(ty));
    // The u8 payload is supported by the same leaf registry used for composed values.
    assert_eq!(missing.try_equal(&missing), Ok(true));
    for (left, right) in [(&missing, &failed), (&failed, &missing)] {
        assert!(
            left.try_equal(right)
                .unwrap_err()
                .contains("incompatible native equality")
        );
    }

    struct Unsupported;
    let unsupported = Value::Native(
        NativeObject::new(
            Rc::new(NativeType::new::<Unsupported>(Type::named("Unsupported"))),
            Unsupported,
        )
        .unwrap(),
    );
    assert!(
        unsupported
            .try_equal(&unsupported)
            .unwrap_err()
            .contains("no registered native equality")
    );
}

#[test]
fn standalone_native_leaf_comparison_checks_the_rils_type() {
    let boolean = Value::from(rils_execution::value::native_bool(true));
    let character = Value::from(rils_execution::value::native_char('x'));
    assert_eq!(boolean.try_equal(&character), Ok(false));
    assert_eq!(character.try_equal(&boolean), Ok(false));
}

#[test]
fn native_ops_equality_uses_the_leaf_registry() {
    use rils_execution::value::{native_bool, native_char, native_ops};

    assert_eq!(
        native_ops::equal(&native_bool(true), &native_bool(true)),
        Ok(true)
    );
    assert_eq!(
        native_ops::equal(&native_bool(true), &native_bool(false)),
        Ok(false)
    );
    assert_eq!(
        native_ops::equal(&native_char('a'), &native_char('a')),
        Ok(true)
    );
    assert_eq!(
        native_ops::equal(&native_bool(true), &native_char('a')),
        Ok(false)
    );
}

#[test]
fn option_and_result_comparison_checks_tags_and_full_type_witnesses() {
    let none = |ty: &Type| {
        native(
            rils_execution::value::storage::TypedStorageContext::new(&[], &[])
                .construct_option(&Type::Option(Box::new(ty.clone())), None)
                .unwrap(),
            &Type::Option(Box::new(ty.clone())),
        )
    };
    assert_eq!(
        none(&Type::String).try_equal(&none(&Type::String)),
        Ok(true)
    );
    assert_eq!(none(&Type::String).try_equal(&none(&Type::I32)), Ok(false));
    assert_eq!(
        none(&Type::String).try_equal(&some(
            Value::from(rils_execution::value::native_string("text")),
            &Type::String
        )),
        Ok(false)
    );
    let result = |ok: bool, text: &str| {
        let item = Value::from(rils_execution::value::native_string(text));
        rils_execution::value::storage::TypedStorageContext::new(&[], &[])
            .construct_result(
                &Type::Result(Box::new(Type::String), Box::new(Type::String)),
                if ok { Ok(item) } else { Err(item) },
            )
            .unwrap()
    };
    for (left, right, expected) in [
        (result(true, "x"), result(true, "x"), true),
        (result(false, "x"), result(false, "x"), true),
        (result(true, "x"), result(false, "x"), false),
        (result(true, "x"), result(true, "y"), false),
    ] {
        assert_eq!(left.try_equal(&right), Ok(expected));
    }
}

#[test]
fn sum_comparison_preserves_float_partial_equality() {
    for (left, right, expected) in [
        (0.0, -0.0, true),
        (f64::NAN, f64::NAN, false),
        (f64::INFINITY, f64::INFINITY, true),
    ] {
        assert_eq!(
            some(
                Value::from(rils_execution::value::native_f64(left)),
                &Type::F64
            )
            .try_equal(&some(
                Value::from(rils_execution::value::native_f64(right)),
                &Type::F64
            )),
            Ok(expected)
        );
    }
}

#[test]
fn generated_scalar_equality_accepts_registered_borrowed_representations() {
    let wrapped = value(
        DynamicValue::from_rust(
            DynamicLayout::copy_of::<rils_stdlib::stdlib::integer::Number<i32>>(Type::I32),
            rils_stdlib::stdlib::integer::Number(42_i32),
        )
        .unwrap(),
    );
    let raw = native(
        Value::from(rils_execution::value::native_i32(42)),
        &Type::I32,
    );
    assert_eq!(wrapped.try_equal(&raw), Ok(true));
    assert_eq!(raw.try_equal(&wrapped), Ok(true));
}

fn nested(text: &str, count: i32, length: usize) -> Value {
    let number = DynamicLayout::copy_of::<i32>(Type::I32);
    let string = RecordLayoutResolver::new(&[])
        .resolve(&Type::String)
        .unwrap();
    let record = DynamicLayout::record(
        Type::named("Record"),
        vec![
            ("text".into(), string.clone()),
            ("count".into(), number.clone()),
        ],
    )
    .unwrap();
    let enumeration = DynamicLayout::variant(
        Type::named("Enum"),
        vec![DynamicLayout::copy_of::<()>(Type::Unit), record.clone()],
    )
    .unwrap();
    let vector = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::named("Enum")],
        },
        enumeration.clone(),
    );
    let option = DynamicLayout::option(vector.clone()).unwrap();
    value(
        DynamicValue::some(
            option,
            DynamicValue::sequence(
                vector,
                (0..length)
                    .map(|_| {
                        DynamicValue::variant(
                            enumeration.clone(),
                            1,
                            DynamicValue::record(
                                record.clone(),
                                vec![
                                    DynamicValue::from_rust(
                                        string.clone(),
                                        NativeString::from(text.to_owned()),
                                    )
                                    .unwrap(),
                                    DynamicValue::from_rust(number.clone(), count).unwrap(),
                                ],
                            )
                            .unwrap(),
                        )
                        .unwrap()
                    })
                    .collect(),
            )
            .unwrap(),
        )
        .unwrap(),
    )
}

#[test]
fn nested_records_enums_and_vectors_compare_without_moving_or_leasing_fields() {
    let left = nested("same", 42, 2);
    assert!(!left.is_copy());
    for (right, expected) in [
        (nested("same", 42, 2), true),
        (nested("other", 42, 2), false),
        (nested("same", 41, 2), false),
        (nested("same", 42, 1), false),
    ] {
        assert_eq!(left.try_equal(&right), Ok(expected));
    }
    assert!(!left.has_active_references());
    assert!(!left.is_partially_moved());
    let (borrowed, slot) = reference(left, false);
    let right = nested("same", 42, 2);
    assert_eq!(borrowed_equal(&borrowed, &right), Ok(true));
    drop(borrowed);
    assert!(slot.borrow_mut().take().is_ok());
}

#[test]
fn missing_leaf_equality_reports_an_error_without_cloning_or_dropping() {
    struct Probe(Rc<Cell<usize>>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Rc::new(Cell::new(0));
    let leaf = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let option = DynamicLayout::option(leaf.clone()).unwrap();
    let some = || {
        value(
            DynamicValue::some(
                option.clone(),
                DynamicValue::from_rust(leaf.clone(), Probe(drops.clone())).unwrap(),
            )
            .unwrap(),
        )
    };
    let left = some();
    let right = some();
    assert!(
        left.try_equal(&right)
            .unwrap_err()
            .contains("no registered native equality")
    );
    assert_eq!(
        left.try_equal(&value(DynamicValue::none(option).unwrap())),
        Ok(false)
    );
    assert_eq!(drops.get(), 0);
    drop((left, right));
    assert_eq!(drops.get(), 2);
}

#[test]
fn vec_contains_reads_borrowed_string_and_record_needles() {
    let symbol = rils_builtins::builtin("Vec")
        .unwrap()
        .member("contains")
        .unwrap()
        .native_symbol
        .unwrap();
    let string = RecordLayoutResolver::new(&[])
        .resolve(&Type::String)
        .unwrap();
    let vector = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::String],
        },
        string.clone(),
    );
    let values = value(
        DynamicValue::sequence(
            vector,
            vec![DynamicValue::from_rust(string, NativeString::from("needle".to_owned())).unwrap()],
        )
        .unwrap(),
    );
    let (receiver, slot) = reference(values, true);
    for (text, expected) in [("needle", true), ("absent", false)] {
        let (needle, _) = reference(
            Value::from(rils_execution::value::native_string(text)),
            false,
        );
        assert_eq!(
            call_native_symbol(symbol, &[receiver.clone(), needle]).unwrap(),
            Ok(Value::from(rils_execution::value::native_bool(expected)))
        );
    }
    drop(receiver);
    assert!(slot.borrow_mut().take().is_ok());

    let record = nested("needle", 42, 1);
    let (needle, _) = reference(nested("needle", 42, 1), false);
    let Value::Dynamic(object) = record else {
        unreachable!()
    };
    let item_layout = object.descriptor().layout_handle();
    let vector = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![item_layout.rils_type().clone()],
        },
        item_layout,
    );
    let item = object.into_value().ok().expect("unique nested item");
    let (receiver, _) = reference(
        value(DynamicValue::sequence(vector, vec![item]).unwrap()),
        true,
    );
    assert_eq!(
        call_native_symbol(symbol, &[receiver, needle]).unwrap(),
        Ok(Value::from(rils_execution::value::native_bool(true)))
    );
}

#[test]
fn native_aggregate_reference_leaves_preserve_reference_identity() {
    let (reference, _) = reference(Value::from(rils_execution::value::native_i32(42)), false);
    let separate = reference.clone();
    let ty = Type::of_value(&reference).unwrap();
    let option = some(reference.clone(), &ty);
    assert_eq!(option.try_equal(&some(separate, &ty)), Ok(true));
    // A second reference to an equal value has a different reference identity.
    let (other, _) = self::reference(Value::from(rils_execution::value::native_i32(42)), false);
    assert_eq!(option.try_equal(&some(other, &ty)), Ok(false));
    assert_eq!(reference.try_equal(&reference), Ok(true));
}

#[test]
fn comparison_rejects_native_fields_that_have_been_moved() {
    let string = RecordLayoutResolver::new(&[])
        .resolve(&Type::String)
        .unwrap();
    let layout =
        DynamicLayout::record(Type::named("Record"), vec![("text".into(), string.clone())])
            .unwrap();
    let make = || {
        DynamicValue::record(
            layout.clone(),
            vec![
                DynamicValue::from_rust(string.clone(), NativeString::from("owned".to_owned()))
                    .unwrap(),
            ],
        )
        .unwrap()
    };
    let mut moved = make();
    let item = moved.take_path_field(&[DynamicPathStep::Field(0)]).unwrap();
    assert!(
        value(moved)
            .try_equal(&value(make()))
            .unwrap_err()
            .contains("moved")
    );
    drop(item);
}

#[test]
fn comparison_reports_conflicting_access_and_releases_read_guards() {
    let (borrowed, slot) = reference(
        Value::from(rils_execution::value::native_string("original")),
        true,
    );
    let other = Value::from(rils_execution::value::native_string("original"));
    {
        let _writing = slot.borrow_mut();
        assert!(
            borrowed_equal(&borrowed, &other)
                .unwrap_err()
                .contains("mutably accessed")
        );
    }
    assert_eq!(borrowed_equal(&borrowed, &other), Ok(true));
    let Some(reference) = borrowed.as_reference() else {
        unreachable!()
    };
    reference
        .write(Value::from(rils_execution::value::native_string("changed")))
        .unwrap();
    assert_eq!(borrowed_equal(&borrowed, &other), Ok(false));
}

#[test]
fn vec_contains_compares_reference_elements_by_referent_value() {
    let symbol = rils_builtins::builtin("Vec")
        .unwrap()
        .member("contains")
        .unwrap()
        .native_symbol
        .unwrap();
    let (item, _) = reference(Value::from(rils_execution::value::native_i32(42)), false);
    let ty = Type::of_value(&item).unwrap();
    let item_layout = RecordLayoutResolver::new(&[]).resolve(&ty).unwrap();
    let layout = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![ty],
        },
        item_layout.clone(),
    );
    let payload = NativeRecordCodec::new()
        .into_native(item.clone(), item_layout)
        .unwrap();
    let collection = value(DynamicValue::sequence(layout, vec![payload]).unwrap());
    {
        let (receiver, _) = reference(collection, false);
        let (other, _) = reference(Value::from(rils_execution::value::native_i32(42)), false);
        let (different, _) = reference(Value::from(rils_execution::value::native_i32(43)), false);
        for (needle, expected) in [(item.clone(), true), (other, true), (different, false)] {
            let (argument, _) = reference(needle, false);
            assert_eq!(
                call_native_symbol(symbol, &[receiver.clone(), argument]).unwrap(),
                Ok(Value::from(rils_execution::value::native_bool(expected)))
            );
        }
    }
}
