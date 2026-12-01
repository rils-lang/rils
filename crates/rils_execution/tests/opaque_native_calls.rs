use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{
        NativeOwnedContext, call_native_constructor_symbol, call_native_owned_symbol,
        call_native_symbol,
    },
    value::{
        NativeObject, NativeType, ReferenceValue, dynamic_option,
        native_instance::NativeInstancePlace, storage::TypedStorageContext,
    },
};

fn symbol(owner: &str, method: &str) -> &'static str {
    rils_builtins::builtin(owner)
        .unwrap()
        .member(method)
        .unwrap()
        .native_symbol
        .unwrap()
}

fn shared(owner: &str, method: &str, value: &Value) -> Value {
    call_native_symbol(symbol(owner, method), std::slice::from_ref(value))
        .unwrap()
        .unwrap()
}

fn count(owner: &str, method: &str, value: &Value) -> usize {
    shared(owner, method, value).get_cloned::<usize>().unwrap()
}

fn reference(value: Value) -> Value {
    let mut slot = StorageSlot::uninitialized(false);
    slot.initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(
        Rc::new(RefCell::new(slot)),
        false,
    )))
}

fn representation(value: Value, shape: &str) -> Value {
    match shape {
        "owned" => value,
        "reference" => reference(value),
        "nested reference" => reference(reference(value)),
        "projection" => {
            let ty = Type::of_value(&value).unwrap();
            let Value::Dynamic(tuple) = TypedStorageContext::new(&[], &[])
                .construct_tuple(&Type::Tuple(vec![ty]), vec![value])
                .unwrap()
            else {
                panic!("tuple uses native storage");
            };
            Value::from_reference(Rc::new(
                NativeInstancePlace::new(tuple)
                    .unwrap()
                    .field("0")
                    .unwrap()
                    .borrow(false, None)
                    .unwrap(),
            ))
        }
        _ => unreachable!(),
    }
}

struct Payload(Rc<Cell<usize>>);

impl Drop for Payload {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn opaque_shared_calls_preserve_counts_and_expired_result_types_through_references() {
    for shape in ["owned", "reference", "nested reference", "projection"] {
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(NativeType::new::<Payload>(Type::named("Payload")));
        let value = Value::Native(NativeObject::new(descriptor, Payload(drops.clone())).unwrap());
        let owner = call_native_owned_symbol(
            symbol("Rc", "new"),
            vec![value],
            &NativeOwnedContext::default(),
        )
        .unwrap()
        .unwrap();
        let copy = shared("Clone", "clone", &owner);
        let owner = representation(owner, shape);
        let observer = shared("Rc", "downgrade", &owner);
        let weak_copy = shared("Clone", "clone", &observer);
        let observer = representation(observer, shape);

        for _ in 0..3 {
            assert_eq!(count("Rc", "strong_count", &owner), 2, "{shape}");
            assert_eq!(count("Weak", "strong_count", &observer), 2, "{shape}");
            assert_eq!(count("Weak", "weak_count", &observer), 2, "{shape}");
        }
        drop(weak_copy);
        assert_eq!(count("Weak", "weak_count", &observer), 1, "{shape}");
        let upgraded = dynamic_option::take_owned(shared("Weak", "upgrade", &observer))
            .unwrap()
            .unwrap();
        assert_eq!(count("Rc", "strong_count", &upgraded), 3, "{shape}");
        drop(owner);
        assert_eq!(count("Rc", "strong_count", &upgraded), 2, "{shape}");
        drop(copy);
        assert_eq!(count("Rc", "strong_count", &upgraded), 1, "{shape}");
        assert_eq!(drops.get(), 0, "{shape}");
        drop(upgraded);
        assert_eq!(drops.get(), 1, "{shape}");
        assert_eq!(count("Weak", "strong_count", &observer), 0, "{shape}");

        let expired = shared("Weak", "upgrade", &observer);
        assert_eq!(
            Type::of_value(&expired),
            Some(Type::Option(Box::new(Type::Named {
                name: "Rc".into(),
                arguments: vec![Type::named("Payload")],
            }))),
            "{shape}"
        );
        assert!(
            dynamic_option::take_owned(expired).unwrap().is_none(),
            "{shape}"
        );
        drop(observer);
        assert_eq!(drops.get(), 1, "{shape}");
    }
}

#[test]
fn owned_opaque_methods_cannot_consume_a_borrowed_receiver() {
    for shape in ["reference", "nested reference", "projection"] {
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(NativeType::new::<Payload>(Type::named("Payload")));
        let value = Value::Native(NativeObject::new(descriptor, Payload(drops.clone())).unwrap());
        let boxed = call_native_owned_symbol(
            symbol("Box", "new"),
            vec![value],
            &NativeOwnedContext::default(),
        )
        .unwrap()
        .unwrap();
        let borrowed = representation(boxed, shape);
        let result = call_native_owned_symbol(
            symbol("Box", "into_inner"),
            vec![borrowed.clone()],
            &NativeOwnedContext::default(),
        )
        .unwrap();
        assert!(result.is_err(), "{shape}");
        assert_eq!(drops.get(), 0, "{shape}: rejected call retains the source");
        drop(borrowed);
        assert_eq!(drops.get(), 1, "{shape}");
    }
}

#[test]
fn opaque_constructors_normalize_qualified_expected_types() {
    for (owner, qualified) in [("Box", "core::boxed::Box"), ("Rc", "core::rc::Rc")] {
        let result = call_native_constructor_symbol(
            symbol(owner, "new"),
            vec![Value::from(rils_execution::value::native_i32(7))],
            &NativeOwnedContext::default(),
            Some(&Type::Named {
                name: qualified.into(),
                arguments: vec![Type::I32],
            }),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            Type::of_value(&result),
            Some(Type::Named {
                name: owner.into(),
                arguments: vec![Type::I32],
            })
        );
    }
}

#[test]
fn scalar_results_use_their_own_registration_even_when_the_child_shares_the_language_type() {
    let descriptor = Rc::new(
        NativeType::new::<usize>(Type::USIZE)
            .with_copy::<usize>()
            .register_method("child_only", |_| {
                Ok(Value::from(rils_execution::value::native_unit()))
            }),
    );
    let child = Value::Native(NativeObject::new(descriptor, 17usize).unwrap());
    let owner = call_native_owned_symbol(
        symbol("Rc", "new"),
        vec![child],
        &NativeOwnedContext::default(),
    )
    .unwrap()
    .unwrap();
    let observer = shared("Rc", "downgrade", &owner);
    for (name, value) in [("Rc", &owner), ("Weak", &observer)] {
        let result = shared(name, "strong_count", value);
        assert_eq!(result.get_cloned::<usize>().unwrap(), 1);
        let Value::Native(result) = result else {
            panic!("count uses the standard scalar representation");
        };
        assert!(result.call("child_only", &[]).is_none());
    }
}
