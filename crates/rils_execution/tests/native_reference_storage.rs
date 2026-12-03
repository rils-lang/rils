use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    RilsValue, Type, Value,
    environment::{Environment, StorageSlot},
    value::{ReferenceValue, native_instance::NativeInstancePlace, storage::TypedStorageContext},
};

fn initialized(value: Value, mutable: bool) -> StorageSlot {
    let mut slot = StorageSlot::uninitialized(mutable);
    slot.initialize(value);
    slot
}

#[test]
fn references_share_layouts_and_keep_their_host_declarations_metadata_and_leases() {
    use rils_execution::value::{HostObject, HostType};

    let borrow_host = |payload: i32| {
        let ty = Rc::new(HostType {
            name: "Meter".into(),
            base_types: Default::default(),
            copy: false,
            methods: Default::default(),
        });
        let value = Value::HostObject(Rc::new(HostObject {
            type_definition: ty.clone(),
            payload: Rc::new(payload),
        }));
        let slot = Rc::new(RefCell::new(initialized(value, true)));
        let reference =
            Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), true)));
        (ty, slot, reference)
    };
    let (left_host, left_slot, left) = borrow_host(1);
    let (right_host, right_slot, right) = borrow_host(2);
    let (Value::Dynamic(first), Value::Dynamic(second)) = (&left, &right) else {
        panic!("expected reference handles");
    };
    assert!(
        first
            .descriptor()
            .layout()
            .same_node(second.descriptor().layout())
    );
    first
        .descriptor()
        .metadata_or_insert_with(|| Rc::new(17_u32));
    assert!(second.descriptor().metadata::<u32>().is_none());
    assert!(Rc::ptr_eq(
        &left.host_type_definition().unwrap().unwrap(),
        &left_host
    ));
    assert!(Rc::ptr_eq(
        &right.host_type_definition().unwrap().unwrap(),
        &right_host
    ));
    assert!(left_slot.borrow_mut().take().is_err());
    drop(left);
    assert!(left_slot.borrow_mut().take().is_ok());
    assert!(right_slot.borrow_mut().take().is_err());
    drop(right);
    assert!(right_slot.borrow_mut().take().is_ok());
}

#[test]
fn an_unreadable_referent_does_not_fix_the_type_of_later_handles() {
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    let reference = Rc::new(ReferenceValue::new_storage(slot.clone(), false));
    let wrap = || Value::from_reference(reference.clone());
    let ref_type = |inner| Type::Reference {
        mutable: false,
        inner: Box::new(inner),
    };
    let unreadable = wrap();
    let Value::Dynamic(object) = &unreadable else {
        panic!("expected reference handle");
    };
    assert_eq!(
        object.descriptor().layout().rils_type(),
        &ref_type(Type::Unknown)
    );
    assert_eq!(Type::of_value(&unreadable), None);
    assert!(unreadable.as_reference().unwrap().read().is_err());

    slot.borrow_mut()
        .initialize(rils_execution::value::native_i32(7).into());
    let readable = wrap();
    let Value::Dynamic(object) = &readable else {
        panic!("expected reference handle");
    };
    assert_eq!(
        object.descriptor().layout().rils_type(),
        &ref_type(Type::I32)
    );
    assert_eq!(Type::of_value(&unreadable), Some(ref_type(Type::I32)));
    assert_eq!(
        readable
            .as_reference()
            .unwrap()
            .read()
            .unwrap()
            .get_cloned::<i32>(),
        Ok(7)
    );
}

#[test]
fn reference_reads_copy_values_but_never_clone_noncopy_payloads() {
    for value in [
        Value::from(rils_execution::value::native_i32(42)),
        Value::from(rils_execution::value::native_string("retained")),
    ] {
        let copy = value.is_copy();
        let ty = Type::of_value(&value).unwrap();
        let slot = Rc::new(RefCell::new(initialized(value, true)));
        let reference = Rc::new(ReferenceValue::new_storage(slot.clone(), true));
        assert_eq!(reference.read().is_ok(), copy);
        let nested_slot = Rc::new(RefCell::new(initialized(
            Value::from_reference(reference.clone()),
            false,
        )));
        let nested = Rc::new(ReferenceValue::new_storage(nested_slot, false));
        let nested_error = nested.read().unwrap_err();
        assert!(
            nested_error.contains("shared reference")
                || nested_error.contains("cannot be read")
                || nested_error.contains("non-Copy"),
            "{nested_error}"
        );
        let copied_reference = nested.projection_next().unwrap().unwrap();
        assert!(!copied_reference.mutable);
        let writing = slot.borrow_mut();
        assert!(reference.read().is_err());
        drop(writing);
        drop(copied_reference);
        drop(nested);
        drop(reference);
        let original = slot.borrow_mut().take().unwrap();
        let tuple = TypedStorageContext::new(&[], &[])
            .construct_tuple(&Type::Tuple(vec![ty]), vec![original])
            .unwrap();
        let Value::Dynamic(tuple) = tuple else {
            unreachable!()
        };
        let field = NativeInstancePlace::new(tuple).unwrap().field("0").unwrap();
        let reference = field.borrow(false, None).unwrap();
        assert_eq!(reference.read().is_ok(), copy);
        if copy {
            assert_eq!(reference.read().unwrap().get_cloned::<i32>().unwrap(), 42);
        } else {
            assert!(
                Value::from_reference(Rc::new(reference))
                    .with_ref::<String, _>(|text| text == "retained")
                    .unwrap()
            );
        }
    }
}

#[test]
fn copied_native_leases_block_moves_until_the_last_copy_drops() {
    let slot = Rc::new(RefCell::new(initialized(
        Value::from(rils_execution::value::native_string("owned")),
        true,
    )));
    let mut_reference =
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), true)));
    assert!(matches!(mut_reference, Value::Dynamic(_)));
    assert!(!mut_reference.is_copy());
    let mut mut_binding = initialized(mut_reference, false);
    let moved_mut = mut_binding.take().unwrap();
    assert!(mut_binding.take().is_err());
    moved_mut
        .as_reference()
        .unwrap()
        .write(Value::from(rils_execution::value::native_string("changed")))
        .unwrap();
    drop(moved_mut);

    let reference =
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), false)));
    assert!(matches!(reference, Value::Dynamic(_)));
    assert!(reference.is_copy());
    let mut binding = initialized(reference, false);
    let first = binding.take().unwrap();
    let second = binding.take().unwrap();
    binding.clear();
    assert!(slot.borrow_mut().take().is_err());
    assert!(second.as_reference().unwrap().read().is_err());
    assert!(
        second
            .with_ref::<String, _>(|text| text == "changed")
            .unwrap()
    );
    drop(first);
    assert!(slot.borrow_mut().take().is_err());
    drop(second);
    assert_eq!(
        slot.borrow_mut()
            .take()
            .unwrap()
            .get_cloned::<String>()
            .ok()
            .as_deref(),
        Some("changed")
    );
}

#[test]
fn composed_reference_copies_preserve_identity_type_and_local_origin() {
    let environment = Environment::global();
    environment.borrow_mut().define(
        "number",
        Value::from(rils_execution::value::native_i32(1)),
        true,
        None,
    );
    let slot = environment.borrow().slot("number").unwrap();
    let shared = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), false)));
    let shared_ty = Type::of_value(&shared).unwrap();
    let shared_tuple = TypedStorageContext::new(&[], &[])
        .construct_tuple(
            &Type::Tuple(vec![shared_ty.clone()]),
            vec![shared.clone_owned().unwrap()],
        )
        .unwrap();
    let shared_tuple = shared_tuple.clone_owned().unwrap();
    assert!(shared_tuple.is_copy());
    assert!(shared_tuple.contains_reference());
    assert!(shared_tuple.contains_local_reference(&environment));
    drop(shared_tuple);
    drop(shared);

    let reference = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)));
    let ty = Type::of_value(&reference).unwrap();
    let tuple = TypedStorageContext::new(&[], &[])
        .construct_tuple(&Type::Tuple(vec![ty.clone()]), vec![reference])
        .unwrap();
    assert!(!tuple.is_copy());
    assert!(tuple.clone_owned().is_err());
    assert!(tuple.contains_reference());
    assert!(tuple.contains_local_reference(&environment));
    let Value::Dynamic(tuple) = tuple else {
        panic!("native tuple expected")
    };
    let decoded = NativeInstancePlace::new(tuple)
        .unwrap()
        .field("0")
        .unwrap()
        .take()
        .unwrap();
    assert_eq!(Type::of_value(&decoded), Some(ty));
    assert!(decoded.contains_local_reference(&environment));
    decoded
        .as_reference()
        .unwrap()
        .write(Value::from(rils_execution::value::native_i32(42)))
        .unwrap();
    assert_eq!(
        decoded
            .as_reference()
            .unwrap()
            .read()
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(42)
    );
    assert_eq!(
        environment
            .borrow()
            .get("number")
            .unwrap()
            .get_cloned::<i32>()
            .ok(),
        Some(42)
    );
}

#[test]
fn shared_reference_rejects_writes_after_native_roundtrip() {
    let slot = Rc::new(RefCell::new(initialized(
        Value::from(rils_execution::value::native_i32(7)),
        true,
    )));
    let reference =
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), false)));
    let copied = reference.clone_owned().unwrap();
    assert!(
        copied
            .as_reference()
            .unwrap()
            .write(Value::from(rils_execution::value::native_i32(8)))
            .is_err()
    );
    assert_eq!(
        slot.borrow().read().unwrap().get_cloned::<i32>().ok(),
        Some(7)
    );
    assert_eq!(
        RilsValue::new(copied)
            .with_ref::<i32, _>(|value| *value)
            .unwrap(),
        7
    );
}
