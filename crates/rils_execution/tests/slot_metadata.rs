use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use rils_execution::{
    Type, Value,
    runtime_builtins::{
        NativeOwnedContext, call_native_constructor_symbol, call_native_owned_symbol,
        call_native_symbol,
    },
    value::{
        NativeObject, NativeType, dynamic_option, native_instance::NativeInstancePlace,
        record_codec::NativeRecordCodec, storage::TypedStorageContext,
    },
};
use rils_value::{DynamicLayout, DynamicObject, DynamicType, DynamicValue};

struct Payload(u32);

fn payload_descriptor() -> Rc<NativeType> {
    Rc::new(
        NativeType::new::<Payload>(Type::named("Payload")).register_method("read", |context| {
            context.receiver::<Payload, _>(|value| {
                Value::from(rils_execution::value::native_u32(value.0))
            })
        }),
    )
}

fn symbol(owner: &str, method: &str) -> &'static str {
    rils_builtins::builtin_member(owner, method)
        .unwrap()
        .native_symbol
        .unwrap()
}

fn unregistered_none(descriptor: &NativeType) -> Value {
    let layout = DynamicLayout::option(descriptor.layout_handle()).unwrap();
    Value::Dynamic(
        DynamicObject::new(
            Rc::new(DynamicType::new(layout.clone())),
            DynamicValue::none(layout).unwrap(),
        )
        .unwrap(),
    )
}

fn some(value: Value) -> Value {
    TypedStorageContext::new(&[], &[])
        .construct_option(
            &Type::Option(Box::new(Type::of_value(&value).unwrap())),
            Some(value),
        )
        .unwrap()
}

fn new_slot(owner: &str, initial: Value) -> Value {
    call_native_constructor_symbol(
        symbol(owner, "new"),
        vec![initial],
        &NativeOwnedContext::default(),
        None,
    )
    .unwrap()
    .unwrap()
}

fn single_field_tuple(value: Value) -> Value {
    TypedStorageContext::new(&[], &[])
        .construct_tuple(
            &Type::Tuple(vec![Type::of_value(&value).unwrap()]),
            vec![value],
        )
        .unwrap()
}

fn first_field(value: &Value) -> NativeInstancePlace {
    let Value::Dynamic(object) = value else {
        panic!("tuple uses composed native storage");
    };
    NativeInstancePlace::new(object.clone())
        .unwrap()
        .field("0")
        .unwrap()
}

fn replace(owner: &str, method: &str, receiver: &Value, input: Value) -> Result<Value, String> {
    call_native_owned_symbol(
        symbol(owner, method),
        vec![receiver.clone(), input],
        &NativeOwnedContext::default(),
    )
    .unwrap()
}

fn retains_payload_registration(receiver: &Value, descriptor: &Rc<NativeType>) -> bool {
    let Value::Dynamic(receiver) = receiver else {
        panic!("slot uses composed native storage");
    };
    let codec = receiver
        .descriptor()
        .metadata::<NativeRecordCodec>()
        .unwrap();
    // Decode independent bytes through the owner's public codec API: an absent
    // registration yields a dynamic leaf; a retained one restores its methods.
    let probe = codec
        .from_native(DynamicValue::from_rust(descriptor.layout_handle(), Payload(0)).unwrap())
        .unwrap();
    match probe {
        Value::Native(probe) => {
            assert!(Rc::ptr_eq(descriptor, &probe.descriptor_handle()));
            true
        }
        Value::Dynamic(_) => false,
        _ => panic!("custom payload stays native"),
    }
}

#[test]
fn sequence_inserts_publish_only_successfully_installed_nested_registrations() {
    use rils_execution::environment::Environment;
    use rils_execution::value::{ReferenceValue, native_instance};
    use rils_stdlib::storage::Contiguous;

    for (owner, method) in [("Vec", "push"), ("VecDeque", "push_front")] {
        let descriptor = payload_descriptor();
        let item = DynamicLayout::option(descriptor.layout_handle()).unwrap();
        let ty = Type::Named {
            name: owner.into(),
            arguments: vec![item.rils_type().clone()],
        };
        let layout = DynamicLayout::sequence::<Contiguous>(ty, item.clone());
        let payload =
            DynamicValue::sequence(layout, vec![DynamicValue::none(item).unwrap()]).unwrap();
        let lease = payload.sequence_borrows().unwrap().reference(0).unwrap();
        let stored =
            native_instance::from_native(payload, Rc::new(NativeRecordCodec::new())).unwrap();
        let env = Environment::global();
        env.borrow_mut()
            .define("values", stored.clone(), true, None);
        let receiver = Value::from_reference(Rc::new(ReferenceValue::new_storage(
            env.borrow().slot("values").unwrap(),
            true,
        )));
        let input = || {
            some(
                NativeObject::new(descriptor.clone(), Payload(31))
                    .unwrap()
                    .into(),
            )
        };
        let error = replace(owner, method, &receiver, input()).unwrap_err();
        assert!(error.contains("referenced"), "{error}");
        assert!(!retains_payload_registration(&stored, &descriptor));
        drop(lease);
        if owner == "Vec" {
            let error = call_native_owned_symbol(
                symbol(owner, "insert"),
                vec![
                    receiver.clone(),
                    rils_execution::value::native_usize(99).into(),
                    input(),
                ],
                &NativeOwnedContext::default(),
            )
            .unwrap()
            .unwrap_err();
            assert!(error.contains("out of bounds"), "{error}");
            assert!(!retains_payload_registration(&stored, &descriptor));
        }
        replace(owner, method, &receiver, input()).unwrap();
        assert!(retains_payload_registration(&stored, &descriptor));
    }
}

fn assert_payload(value: Value, descriptor: &Rc<NativeType>, expected: u32) {
    let Value::Native(value) = dynamic_option::take_owned(value).unwrap().unwrap() else {
        panic!("replacement restores the registered child descriptor");
    };
    assert!(Rc::ptr_eq(descriptor, &value.descriptor_handle()));
    assert_eq!(
        value
            .call("read", &[])
            .unwrap()
            .unwrap()
            .get_cloned::<u32>()
            .unwrap(),
        expected
    );
}

#[test]
fn successful_slot_mutations_retain_new_child_registrations() {
    for (owner, method) in [("Cell", "set"), ("Cell", "replace"), ("RefCell", "replace")] {
        let descriptor = payload_descriptor();
        let receiver = new_slot(owner, unregistered_none(&descriptor));
        assert!(!retains_payload_registration(&receiver, &descriptor));
        let input = some(Value::Native(
            NativeObject::new(descriptor.clone(), Payload(42)).unwrap(),
        ));

        let previous = replace(owner, method, &receiver, input).unwrap();
        if method == "set" {
            assert!(previous.is_unit());
        } else {
            assert!(dynamic_option::take_owned(previous).unwrap().is_none());
        }
        assert!(retains_payload_registration(&receiver, &descriptor));

        let restored =
            replace(owner, "replace", &receiver, unregistered_none(&descriptor)).unwrap();
        assert_payload(restored, &descriptor, 42);
    }
}

#[test]
fn rejected_slot_mutations_do_not_publish_input_registrations() {
    for method in ["borrow", "borrow_mut"] {
        let descriptor = payload_descriptor();
        let receiver = new_slot("RefCell", unregistered_none(&descriptor));
        let lease = call_native_symbol(symbol("RefCell", method), std::slice::from_ref(&receiver))
            .unwrap()
            .unwrap();
        assert!(lease.as_reference().is_some());

        let input = some(Value::Native(
            NativeObject::new(descriptor.clone(), Payload(13)).unwrap(),
        ));
        assert!(replace("RefCell", "replace", &receiver, input).is_err());
        assert!(!retains_payload_registration(&receiver, &descriptor));
        drop(lease);

        // Releasing the lease permits the same call and publishes its context.
        let input = some(Value::Native(
            NativeObject::new(descriptor.clone(), Payload(27)).unwrap(),
        ));
        let previous = replace("RefCell", "replace", &receiver, input).unwrap();
        assert!(dynamic_option::take_owned(previous).unwrap().is_none());
        assert!(retains_payload_registration(&receiver, &descriptor));
        let restored = replace(
            "RefCell",
            "replace",
            &receiver,
            unregistered_none(&descriptor),
        )
        .unwrap();
        assert_payload(restored, &descriptor, 27);
    }
}

#[test]
fn rejected_field_assignments_do_not_publish_input_registrations() {
    for mutable in [false, true] {
        let descriptor = payload_descriptor();
        let owner = single_field_tuple(unregistered_none(&descriptor));
        let field = first_field(&owner);
        assert!(!retains_payload_registration(&owner, &descriptor));
        let lease = field.borrow(mutable, None).unwrap();

        let input = some(Value::Native(
            NativeObject::new(descriptor.clone(), Payload(13)).unwrap(),
        ));
        assert!(field.assign(input).is_err());
        assert!(!retains_payload_registration(&owner, &descriptor));
        assert!(
            !field
                .with_view(|view| view.option_is_some())
                .unwrap()
                .unwrap()
        );
        drop(lease);

        let input = some(Value::Native(
            NativeObject::new(descriptor.clone(), Payload(27)).unwrap(),
        ));
        field.assign(input).unwrap();
        assert!(retains_payload_registration(&owner, &descriptor));
        assert_payload(field.take().unwrap(), &descriptor, 27);
    }
}

#[test]
fn set_returns_standard_unit_without_discarding_the_childs_unit_registration() {
    let descriptor = Rc::new(
        NativeType::new::<()>(Type::Unit).register_method("child_only", |_| {
            Ok(Value::from(rils_execution::value::native_bool(true)))
        }),
    );
    let receiver = new_slot("Cell", unregistered_none(&descriptor));
    let input = some(Value::Native(
        NativeObject::new(descriptor.clone(), ()).unwrap(),
    ));
    let result = replace("Cell", "set", &receiver, input).unwrap();
    assert!(result.is_unit());
    let Value::Native(result) = result else {
        panic!("set returns the standard native unit");
    };
    assert!(result.call("child_only", &[]).is_none());

    let restored = replace("Cell", "replace", &receiver, unregistered_none(&descriptor)).unwrap();
    let Value::Native(restored) = dynamic_option::take_owned(restored).unwrap().unwrap() else {
        panic!("the stored child keeps its original unit descriptor");
    };
    assert!(Rc::ptr_eq(&descriptor, &restored.descriptor_handle()));
    assert!(
        restored
            .call("child_only", &[])
            .unwrap()
            .unwrap()
            .get_cloned::<bool>()
            .unwrap()
    );
}

struct DropProbe(Option<Box<dyn FnOnce()>>);

impl Drop for DropProbe {
    fn drop(&mut self) {
        if let Some(observe) = self.0.take() {
            observe();
        }
    }
}

#[test]
fn replacement_publishes_metadata_before_the_old_values_drop_callback_runs() {
    for (owner, method) in [
        ("Cell", "set"),
        ("Cell", "replace"),
        ("RefCell", "replace"),
        ("RefCell", "write"),
        ("tuple", "assign"),
    ] {
        let descriptor = Rc::new(
            NativeType::new::<DropProbe>(Type::named("DropProbe"))
                .register_method("registered", |_| {
                    Ok(Value::from(rils_execution::value::native_bool(true)))
                }),
        );
        let current_owner = Rc::new(RefCell::new(None::<Weak<DynamicType<Value>>>));
        let observed_registration = Rc::new(Cell::new(None));
        let observe = {
            let current_owner = current_owner.clone();
            let observed_registration = observed_registration.clone();
            let descriptor = descriptor.clone();
            move || {
                // Read the live owner's metadata during Drop without retaining
                // its payload or creating a receiver -> callback -> receiver cycle.
                let decoded = current_owner
                    .borrow()
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .and_then(|owner| owner.metadata::<NativeRecordCodec>())
                    .and_then(|codec| {
                        codec
                            .from_native(
                                DynamicValue::from_rust(
                                    descriptor.layout_handle(),
                                    DropProbe(None),
                                )
                                .unwrap(),
                            )
                            .ok()
                    });
                let registered = match decoded {
                    Some(Value::Native(probe)) => {
                        Rc::ptr_eq(&descriptor, &probe.descriptor_handle())
                            && probe
                                .call("registered", &[])
                                .and_then(Result::ok)
                                .and_then(|value| value.get_cloned::<bool>().ok())
                                == Some(true)
                    }
                    _ => false,
                };
                observed_registration.set(Some(registered));
            }
        };
        let initial = Value::Dynamic(
            DynamicObject::new(
                Rc::new(DynamicType::new(descriptor.layout_handle())),
                DynamicValue::from_rust(
                    descriptor.layout_handle(),
                    DropProbe(Some(Box::new(observe))),
                )
                .unwrap(),
            )
            .unwrap(),
        );
        let receiver = if method == "assign" {
            single_field_tuple(initial)
        } else {
            new_slot(owner, initial)
        };
        let Value::Dynamic(object) = &receiver else {
            panic!("slot uses composed native storage");
        };
        *current_owner.borrow_mut() = Some(Rc::downgrade(&object.descriptor_handle()));
        let input = Value::Native(NativeObject::new(descriptor.clone(), DropProbe(None)).unwrap());

        if method == "assign" {
            first_field(&receiver).assign(input).unwrap();
        } else if method == "write" {
            let reference =
                call_native_symbol(symbol(owner, "borrow_mut"), std::slice::from_ref(&receiver))
                    .unwrap()
                    .unwrap();
            reference.as_reference().unwrap().write(input).unwrap();
        } else {
            let previous = replace(owner, method, &receiver, input).unwrap();
            if method == "replace" {
                assert_eq!(observed_registration.get(), None, "{owner}::{method}");
            } else {
                assert!(previous.is_unit());
            }
            drop(previous);
        }
        assert_eq!(
            observed_registration.get(),
            Some(true),
            "{owner}::{method}: Drop must observe the replacement's registered methods"
        );
    }
}
