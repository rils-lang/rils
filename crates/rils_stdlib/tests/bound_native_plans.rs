use std::{cell::Cell, panic::AssertUnwindSafe, rc::Rc};

use rils_stdlib::{
    Type,
    native::bridge::{
        BoundBorrow, BoundContext, BoundNative, BoundPlan, BoundPlans, DynamicLayout, DynamicValue,
        EnumShape, bind_parameters,
    },
};

#[derive(Default)]
struct Context(BoundPlans);

impl BoundContext for Context {
    fn plan<T: BoundNative>(&self, layout: Rc<DynamicLayout>) -> Result<Rc<BoundPlan<T>>, String> {
        self.0.plan(layout, self)
    }
}

#[test]
fn dynamic_carrier_plans_distinguish_language_and_physical_types() {
    let context = Context::default();
    let integer = DynamicLayout::copy_of::<i32>(Type::I32);
    let string = DynamicLayout::of::<String>(Type::String);
    let integer_plan = context.plan::<DynamicValue>(integer.clone()).unwrap();
    let string_plan = context.plan::<DynamicValue>(string.clone()).unwrap();
    assert!(!Rc::ptr_eq(&integer_plan, &string_plan));
    assert!(Rc::ptr_eq(
        &integer_plan,
        &context
            .plan::<DynamicValue>(DynamicLayout::copy_of::<i32>(Type::I32))
            .unwrap()
    ));
    let other_representation = context
        .plan::<DynamicValue>(DynamicLayout::copy_of::<u32>(Type::I32))
        .unwrap();
    assert!(!Rc::ptr_eq(&integer_plan, &other_representation));
    let text = DynamicValue::from_rust(string, String::from("payload")).unwrap();
    assert!(integer_plan.validate(text.view()).is_err());
    assert!(string_plan.validate(text.view()).is_ok());
    assert!(context.plan::<i32>(text.layout_handle()).is_err());
    assert!(Rc::ptr_eq(
        &integer_plan,
        &context.plan::<DynamicValue>(integer).unwrap()
    ));
}

#[test]
fn caches_do_not_cross_declaration_contexts() {
    let first = Context::default();
    let second = Context::default();
    let layout = DynamicLayout::copy_of::<i32>(Type::I32);
    assert!(!Rc::ptr_eq(
        &first.plan::<DynamicValue>(layout.clone()).unwrap(),
        &second.plan::<DynamicValue>(layout).unwrap()
    ));
}

#[test]
fn unsupported_recursive_binding_fails_without_poisoning_cache() {
    struct Recursive;
    impl BoundNative for Recursive {
        fn bind(
            layout: Rc<DynamicLayout>,
            context: &impl BoundContext,
        ) -> Result<BoundPlan<Self>, String> {
            let _ = context.plan::<Self>(layout)?;
            unreachable!("recursive binding must be rejected")
        }
    }
    let context = Context::default();
    let layout = DynamicLayout::copy_of::<i32>(Type::I32);
    for _ in 0..2 {
        let error = context.plan::<Recursive>(layout.clone()).err().unwrap();
        assert!(error.contains("indirect carrier"), "{error}");
    }
    let plan = context.plan::<i32>(layout.clone()).unwrap();
    assert_eq!(
        plan.decode(DynamicValue::from_rust(layout, 3_i32).unwrap())
            .unwrap(),
        3
    );
}

#[test]
fn bound_generic_names_include_inactive_parameters() {
    let actual = Type::Result(Box::new(Type::I32), Box::new(Type::String));
    let bound = bind_parameters(&actual, "Result", &["T", "E"]).unwrap();
    assert_eq!(bound["T"], Type::I32);
    assert_eq!(bound["E"], Type::String);
    assert!(bind_parameters(&actual, "Option", &["T"]).is_err());
    assert!(bind_parameters(&Type::Option(Box::new(Type::Unknown)), "Option", &["T"]).is_err());
}

#[test]
fn mutable_edit_keeps_effects_on_error_and_unwind() {
    let context = Context::default();
    let layout = DynamicLayout::copy_of::<i32>(Type::I32);
    let plan = context.plan::<i32>(layout.clone()).unwrap();
    let mut value = DynamicValue::from_rust(layout, 1_i32).unwrap();
    let result = plan
        .edit(&mut value, |value| {
            *value = 7;
            Err::<(), _>("method failed")
        })
        .unwrap();
    assert_eq!(result, Err("method failed"));
    assert_eq!(value.with::<i32, _>(|value| *value).unwrap(), 7);

    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let _ = plan.edit(&mut value, |value| {
            *value = 11;
            panic!("method panic")
        });
    }));
    assert!(result.is_err());
    assert_eq!(value.with::<i32, _>(|value| *value).unwrap(), 11);
}

#[test]
fn mutable_preflight_failure_keeps_non_copy_source() {
    let context = Context::default();
    let plan = context
        .plan::<i32>(DynamicLayout::copy_of::<i32>(Type::I32))
        .unwrap();
    let mut value = DynamicValue::from_rust(
        DynamicLayout::of::<String>(Type::String),
        String::from("untouched"),
    )
    .unwrap();
    let called = Cell::new(false);
    assert!(plan.edit(&mut value, |_| called.set(true)).is_err());
    assert!(!called.get());
    assert!(
        value
            .with::<String, _>(|value| value == "untouched")
            .unwrap()
    );
}

#[test]
fn borrowed_dynamic_payload_reads_the_actual_non_copy_value() {
    let context = Context::default();
    let value = DynamicValue::from_rust(
        DynamicLayout::of::<String>(Type::String),
        String::from("actual payload"),
    )
    .unwrap();
    let plan = context.plan::<DynamicValue>(value.layout_handle()).unwrap();
    let borrowed = DynamicValue::borrow(&plan, value.view()).unwrap();
    assert!(
        borrowed
            .with_rust::<String, _>(|value| value == "actual payload")
            .unwrap()
    );
    assert!(
        value
            .with::<String, _>(|value| value == "actual payload")
            .unwrap()
    );
}

#[test]
fn declared_scalar_wrappers_round_trip_without_changing_layout() {
    use rils_stdlib::stdlib::{integer::Number, string::String as NativeString};
    let context = Context::default();
    let integer = DynamicLayout::of::<Number<i32>>(Type::I32);
    let plan = context.plan::<i32>(integer.clone()).unwrap();
    let mut value = DynamicValue::from_rust(integer.clone(), Number(4_i32)).unwrap();
    plan.edit(&mut value, |value| *value += 2).unwrap();
    assert!(integer.compatible_with(value.descriptor()));
    assert_eq!(value.with::<Number<i32>, _>(|value| value.0).unwrap(), 6);

    let string = DynamicLayout::of::<NativeString>(Type::String);
    let plan = context.plan::<String>(string.clone()).unwrap();
    let mut value =
        DynamicValue::from_rust(string.clone(), NativeString::from(String::from("a"))).unwrap();
    plan.edit(&mut value, |value| value.push('b')).unwrap();
    assert!(string.compatible_with(value.descriptor()));
    assert!(
        value
            .with::<NativeString, _>(|value| value.as_ref() == "ab")
            .unwrap()
    );
    assert!(
        context
            .plan::<String>(DynamicLayout::of::<String>(Type::String))
            .is_err()
    );
}

#[test]
fn reversible_dynamic_payload_keeps_one_non_copy_destructor() {
    struct Payload(Rc<Cell<usize>>);
    impl Drop for Payload {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Rc::new(Cell::new(0));
    let layout = DynamicLayout::of::<Payload>(Type::Named {
        name: "Payload".into(),
        arguments: vec![],
    });
    let context = Context::default();
    let plan = context.plan::<DynamicValue>(layout.clone()).unwrap();
    let mut value = DynamicValue::from_rust(layout, Payload(drops.clone())).unwrap();
    assert_eq!(
        plan.edit(&mut value, |_| Err::<(), _>("method failed"))
            .unwrap(),
        Err("method failed")
    );
    assert_eq!(drops.get(), 0);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn enum_field_mapping_preserves_single_record_payload() {
    let record_type = Type::Named {
        name: "Payload".into(),
        arguments: Vec::new(),
    };
    let record = DynamicLayout::record(
        record_type.clone(),
        vec![("data".into(), DynamicLayout::copy_of::<i32>(Type::I32))],
    )
    .unwrap();
    let layout = DynamicLayout::option(record.clone()).unwrap();
    let shape = EnumShape::bind(
        layout.clone(),
        &[("None", &[]), ("Some", &[("0", record_type)])],
    )
    .unwrap();
    let payload = DynamicValue::record(
        record,
        vec![DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), 13_i32).unwrap()],
    )
    .unwrap();
    let value = DynamicValue::some(layout.clone(), payload).unwrap();
    let (index, fields) = shape.active_fields(value.view()).unwrap();
    assert_eq!(index, 1);
    assert_eq!(fields.len(), 1);
    assert_eq!(
        fields[0]
            .field(0)
            .unwrap()
            .with_rust::<i32, _>(|value| *value)
            .unwrap(),
        13
    );
    let (index, fields) = shape.take_checked(value);
    let value = shape.construct_checked(index, fields);
    assert!(value.is_some().unwrap());
    let (index, fields) = shape.take_checked(DynamicValue::none(layout).unwrap());
    assert_eq!(index, 0);
    assert!(fields.is_empty());
    assert!(!shape.construct_checked(index, fields).is_some().unwrap());
}

#[test]
fn enum_field_mapping_handles_unit_tuple_and_named_variants() {
    let integer = DynamicLayout::copy_of::<i32>(Type::I32);
    let string = DynamicLayout::of::<String>(Type::String);
    let layout = DynamicLayout::named_variant(
        Type::Named {
            name: "Envelope".into(),
            arguments: vec![Type::I32, Type::String],
        },
        vec![
            ("Empty".into(), DynamicLayout::copy_of::<()>(Type::Unit)),
            (
                "Pair".into(),
                DynamicLayout::aggregate(
                    Type::Tuple(vec![Type::I32, Type::String]),
                    vec![("0".into(), integer.clone()), ("1".into(), string.clone())],
                )
                .unwrap(),
            ),
            (
                "Named".into(),
                DynamicLayout::record(
                    Type::Named {
                        name: "Envelope::Named".into(),
                        arguments: vec![],
                    },
                    vec![("item".into(), string.clone())],
                )
                .unwrap(),
            ),
        ],
    )
    .unwrap();
    let shape = EnumShape::bind(
        layout,
        &[
            ("Empty", &[]),
            ("Pair", &[("0", Type::I32), ("1", Type::String)]),
            ("Named", &[("item", Type::String)]),
        ],
    )
    .unwrap();
    for (index, fields) in [
        (0, vec![]),
        (
            1,
            vec![
                DynamicValue::from_rust(integer, 2_i32).unwrap(),
                DynamicValue::from_rust(string.clone(), String::from("pair")).unwrap(),
            ],
        ),
        (
            2,
            vec![DynamicValue::from_rust(string, String::from("named")).unwrap()],
        ),
    ] {
        let value = shape.construct_checked(index, fields);
        let (actual, borrowed) = shape.active_fields(value.view()).unwrap();
        assert_eq!(actual, index);
        assert_eq!(borrowed.len(), [0, 2, 1][index]);
        let (actual, fields) = shape.take_checked(value);
        assert_eq!(actual, index);
        assert_eq!(
            shape
                .construct_checked(actual, fields)
                .variant_index()
                .unwrap(),
            index
        );
    }
}
