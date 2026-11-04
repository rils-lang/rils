use std::{cell::Cell, rc::Rc};

use rils_execution::{
    Type, Value,
    iteration::{IntoIteratorResult, into_iterator, next_builtin},
    runtime_builtins::{
        NativeOwnedContext, call_native_constructor_symbol, call_native_owned_symbol,
        call_native_symbol,
    },
    value::{
        NativeObject, NativeType, dynamic_option, native_instance,
        native_instance::NativeInstancePlace, record_codec::NativeRecordCodec,
        storage::TypedStorageContext,
    },
};
use rils_value::{DynamicLayout, DynamicObject, DynamicType, DynamicValue};

struct Payload {
    text: String,
    drops: Rc<Cell<usize>>,
}

impl Drop for Payload {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn round_trip(value: Value, route: &str) -> Value {
    let ty = Type::of_value(&value).unwrap();
    let storage = TypedStorageContext::new(&[], &[]);
    match route {
        "direct" => value,
        "option" => {
            let optional = storage
                .construct_option(&Type::Option(Box::new(ty)), Some(value))
                .unwrap();
            dynamic_option::take_owned(optional).unwrap().unwrap()
        }
        "tuple" => {
            let tuple = storage
                .construct_tuple(&Type::Tuple(vec![ty]), vec![value])
                .unwrap();
            let Value::Dynamic(tuple) = tuple else {
                panic!("tuple uses native storage");
            };
            NativeInstancePlace::new(tuple)
                .unwrap()
                .field("0")
                .unwrap()
                .take()
                .unwrap()
        }
        "vec" => {
            let Value::Dynamic(object) = value else {
                panic!("opaque receiver uses native storage");
            };
            let codec = object.descriptor().metadata::<NativeRecordCodec>().unwrap();
            let layout = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
                Type::Named {
                    name: "Vec".into(),
                    arguments: vec![ty],
                },
                object.descriptor().layout_handle(),
            );
            let vector = native_instance::from_native(
                DynamicValue::sequence(
                    layout,
                    vec![object.into_value().map_err(|error| error.1).unwrap()],
                )
                .unwrap(),
                codec,
            )
            .unwrap();
            let IntoIteratorResult::Ready(mut iterator) = into_iterator(vector).unwrap() else {
                panic!("Vec has a native iterator");
            };
            let value = next_builtin(&mut iterator).unwrap().unwrap().unwrap();
            assert!(next_builtin(&mut iterator).unwrap().unwrap().is_none());
            value
        }
        "nested" => round_trip(round_trip(round_trip(value, "option"), "tuple"), "vec"),
        _ => unreachable!(),
    }
}

#[test]
fn mapped_box_moves_custom_native_values_with_their_original_methods() {
    let symbol = |method| {
        rils_builtins::builtin("Box")
            .unwrap()
            .member(method)
            .unwrap()
            .native_symbol
            .unwrap()
    };
    for route in ["direct", "option", "tuple", "vec", "nested"] {
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(
            NativeType::new::<Payload>(Type::named("Payload")).register_method(
                "length",
                |context| {
                    context.receiver::<Payload, _>(|value| {
                        Value::from(rils_execution::value::native_usize(value.text.len()))
                    })
                },
            ),
        );
        let text = "original".to_owned();
        let address = text.as_ptr();
        let value = Value::Native(
            NativeObject::new(
                descriptor.clone(),
                Payload {
                    text,
                    drops: drops.clone(),
                },
            )
            .unwrap(),
        );
        let context = NativeOwnedContext::default();
        let boxed = call_native_owned_symbol(symbol("new"), vec![value], &context)
            .unwrap()
            .unwrap();
        let boxed = round_trip(boxed, route);
        let restored = call_native_owned_symbol(symbol("into_inner"), vec![boxed], &context)
            .unwrap()
            .unwrap();
        let Value::Native(object) = restored else {
            panic!("{route}: Box must restore the custom descriptor");
        };
        assert!(
            Rc::ptr_eq(&descriptor, &object.descriptor_handle()),
            "{route}"
        );
        assert_eq!(
            object
                .with::<Payload, _>(|value| value.text.as_ptr())
                .unwrap(),
            address,
            "{route}"
        );
        assert_eq!(
            object
                .call("length", &[])
                .unwrap()
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            8,
            "{route}"
        );
        assert_eq!(drops.get(), 0, "{route}");
        drop(object);
        assert_eq!(drops.get(), 1, "{route}");
    }
}

#[test]
fn mapped_calls_reject_inconsistent_types_and_forged_physical_storage() {
    let symbol = |owner, method| {
        rils_builtins::builtin(owner)
            .unwrap()
            .member(method)
            .unwrap()
            .native_symbol
            .unwrap()
    };
    let named = |name: &str, ty| Type::Named {
        name: name.into(),
        arguments: vec![ty],
    };
    for expected in [named("Box", Type::String), named("Rc", Type::I32)] {
        assert!(
            call_native_constructor_symbol(
                symbol("Box", "new"),
                vec![rils_execution::value::native_i32(1).into()],
                &NativeOwnedContext::default(),
                Some(&expected)
            )
            .unwrap()
            .is_err(),
            "{expected}"
        );
    }
    for (owner, method, owned) in [
        ("Box", "into_inner", true),
        ("Rc", "strong_count", false),
        ("Weak", "upgrade", false),
    ] {
        let layout = DynamicLayout::of::<u64>(named(owner, Type::I32));
        let value = Value::Dynamic(
            DynamicObject::new(
                Rc::new(DynamicType::new(layout.clone())),
                DynamicValue::from_rust(layout, 0_u64).unwrap(),
            )
            .unwrap(),
        );
        let result = if owned {
            call_native_owned_symbol(
                symbol(owner, method),
                vec![value],
                &NativeOwnedContext::default(),
            )
        } else {
            call_native_symbol(symbol(owner, method), &[value])
        };
        assert!(result.unwrap().is_err(), "{owner}::{method}");
    }
}

#[test]
fn opaque_cell_keeps_child_methods_after_owned_aggregate_moves() {
    for route in ["option", "tuple", "vec", "nested"] {
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(
            NativeType::new::<Payload>(Type::named("Payload")).register_method(
                "length",
                |context| {
                    context.receiver::<Payload, _>(|value| {
                        Value::from(rils_execution::value::native_usize(value.text.len()))
                    })
                },
            ),
        );
        let text = "original".to_owned();
        let address = text.as_ptr();
        let value = Value::Native(
            NativeObject::new(
                descriptor.clone(),
                Payload {
                    text,
                    drops: drops.clone(),
                },
            )
            .unwrap(),
        );
        let mut codec = NativeRecordCodec::new();
        codec.register_native_type(descriptor.clone()).unwrap();
        let child = codec
            .into_native(value, descriptor.layout_handle())
            .unwrap();
        let cell = call_native_constructor_symbol(
            rils_builtins::builtin_member("Cell", "new")
                .unwrap()
                .native_symbol
                .unwrap(),
            vec![codec.from_native(child).unwrap()],
            &NativeOwnedContext::default(),
            None,
        )
        .unwrap()
        .unwrap();
        let cell = round_trip(cell, route);

        // A composed replacement need not carry a standalone NativeType.
        // The old child's methods must come from the receiver's retained codec.
        let replacement = Value::Dynamic(
            DynamicObject::new(
                Rc::new(DynamicType::new(descriptor.layout_handle())),
                DynamicValue::from_rust(
                    descriptor.layout_handle(),
                    Payload {
                        text: "replacement".into(),
                        drops: drops.clone(),
                    },
                )
                .unwrap(),
            )
            .unwrap(),
        );
        let replaced = call_native_owned_symbol(
            rils_builtins::builtin("Cell")
                .unwrap()
                .member("replace")
                .unwrap()
                .native_symbol
                .unwrap(),
            vec![cell, replacement],
            &NativeOwnedContext::default(),
        )
        .unwrap()
        .unwrap();
        let Value::Native(object) = replaced else {
            panic!("{route}: Cell::replace must restore the child's registered methods");
        };
        assert!(
            Rc::ptr_eq(&descriptor, &object.descriptor_handle()),
            "{route}"
        );
        assert_eq!(
            object.with::<Payload, _>(|value| value.text.as_ptr()),
            Ok(address),
            "{route}: moving does not clone the child"
        );
        assert_eq!(
            object
                .call("length", &[])
                .unwrap()
                .unwrap()
                .get_cloned::<usize>()
                .unwrap(),
            8,
            "{route}"
        );
        assert_eq!(drops.get(), 1, "{route}: the replacement was dropped once");
        drop(object);
        assert_eq!(drops.get(), 2, "{route}: the original was dropped once");
    }
}
