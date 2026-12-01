use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    Type, Value,
    environment::{Environment, StorageSlot},
    runtime_builtins::{publish_native, receiver_reference},
    value::{ReferenceValue, native_i32, native_string},
};
use rils_value::{DynamicLayout, DynamicValue};

fn reference(value: Value) -> Value {
    let mut storage = StorageSlot::uninitialized(true);
    storage.initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(
        Rc::new(RefCell::new(storage)),
        true,
    )))
}

#[test]
fn cyclic_storage_reference_returns_errors() {
    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    storage.borrow_mut().initialize(Value::from(native_i32(1)));
    let handle = Rc::new(ReferenceValue::new_storage(storage.clone(), true));
    let value = Value::from_reference(handle.clone());
    storage
        .borrow_mut()
        .initialize(Value::from_reference(handle.clone()));

    let error = value
        .host_type_definition()
        .err()
        .expect("cyclic host view");
    assert!(error.contains("cyclic"), "{error}");
    let error = value.with_ref::<i32, _>(|number| *number).unwrap_err();
    assert!(error.contains("cyclic"), "{error}");

    // Break the deliberately created Rc cycle without dropping its final
    // reference while StorageSlot is mutably borrowed.
    storage.borrow_mut().clear();
}

#[test]
fn nested_reference_reads_still_reach_the_original_value() {
    let mut value = Value::from(native_i32(42));
    for _ in 0..16 {
        value = reference(value);
    }
    assert!(value.host_type_definition().unwrap().is_none());
    assert_eq!(value.with_ref::<i32, _>(|number| *number), Ok(42));
}

#[test]
fn excessively_deep_reference_reads_are_rejected() {
    let mut value = Value::from(native_i32(42));
    for _ in 0..257 {
        value = reference(value);
    }
    let error = value.with_ref::<i32, _>(|number| *number).unwrap_err();
    assert!(error.contains("excessively deep"), "{error}");
    let error = value
        .host_type_definition()
        .err()
        .expect("reference depth limit");
    assert!(error.contains("excessively deep"), "{error}");
}

#[test]
fn repeated_nested_storage_projections_release_the_source_lease() {
    let source = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    source
        .borrow_mut()
        .initialize(Value::from(native_string("source")));
    let inner = Rc::new(ReferenceValue::new_storage(source.clone(), true));
    let nested = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    nested
        .borrow_mut()
        .initialize(Value::from_reference(inner.clone()));
    drop(inner);
    let outer = Rc::new(ReferenceValue::new_storage(nested.clone(), true));

    for _ in 0..3 {
        let projection = outer.projection_referent().unwrap();
        assert!(projection.mutable);
        assert!(source.borrow_mut().take().is_err());
        drop(projection);
    }

    drop(outer);
    nested.borrow_mut().clear();
    assert!(source.borrow_mut().take().is_ok());
}

#[test]
fn nested_storage_projection_retains_original_referent_after_outer_replacement() {
    let source = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    source
        .borrow_mut()
        .initialize(Value::from(native_string("source")));
    let inner = Rc::new(ReferenceValue::new_storage(source.clone(), true));
    let nested = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    nested
        .borrow_mut()
        .initialize(Value::from_reference(inner.clone()));
    drop(inner);
    let outer = Rc::new(ReferenceValue::new_storage(nested.clone(), true));
    let projection = outer.projection_referent().unwrap();

    let replacement = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    replacement
        .borrow_mut()
        .initialize(Value::from(native_string("replacement")));
    outer
        .write(Value::from_reference(Rc::new(ReferenceValue::new_storage(
            replacement,
            true,
        ))))
        .unwrap();
    assert!(source.borrow_mut().take().is_err());
    drop(projection);
    assert!(source.borrow_mut().take().is_ok());
}

#[test]
fn reborrowing_nested_storage_projection_retains_outer_lexical_source() {
    let parent = Environment::global();
    parent
        .borrow_mut()
        .define("source", Value::from(native_string("source")), true, None);
    let source = parent.borrow().slot("source").unwrap();
    let inner = Rc::new(ReferenceValue::new_storage(source, true));
    let local = Environment::child(parent);
    local
        .borrow_mut()
        .define("inner", Value::from_reference(inner), true, None);
    let outer = Rc::new(ReferenceValue::new_storage(
        local.borrow().slot("inner").unwrap(),
        true,
    ));
    let projection = outer.projection_referent().unwrap();
    assert!(projection.is_local_to(&local));
    let reborrow = projection.reborrow(false).unwrap();
    assert!(reborrow.is_local_to(&local));
}

#[test]
fn copying_through_a_shared_nested_reference_does_not_extract_mutable_references() {
    let item = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    item.borrow_mut().initialize(Value::from(native_i32(42)));
    let mutable = Rc::new(ReferenceValue::new_storage(item, true));
    let reference_type = Type::Reference {
        mutable: true,
        inner: Box::new(Type::I32),
    };
    let reference_layout =
        DynamicLayout::copy_handle_of::<Rc<ReferenceValue>>(reference_type.clone());
    let tuple_layout = DynamicLayout::aggregate(
        Type::Tuple(vec![reference_type]),
        vec![("0".into(), reference_layout.clone())],
    )
    .unwrap();
    let tuple = publish_native(
        DynamicValue::record(
            tuple_layout,
            vec![DynamicValue::from_rust(reference_layout, mutable).unwrap()],
        )
        .unwrap(),
    )
    .unwrap();
    let shared_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    shared_slot.borrow_mut().initialize(tuple);
    let shared = Rc::new(ReferenceValue::new_storage(shared_slot, false));
    let outer = reference(Value::from_reference(shared));
    let error = outer.as_reference().unwrap().copy_native().unwrap_err();
    assert!(error.contains("mutable reference"), "{error}");

    let scalar = publish_native(
        DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), 42i32).unwrap(),
    )
    .unwrap();
    let scalar_slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    scalar_slot.borrow_mut().initialize(scalar);
    let shared = Rc::new(ReferenceValue::new_storage(scalar_slot, false));
    let outer = reference(Value::from_reference(shared));
    let copied = outer
        .as_reference()
        .unwrap()
        .copy_native()
        .unwrap()
        .unwrap();
    assert_eq!(copied.get_cloned::<i32>(), Ok(42));
}

#[test]
fn resolving_nested_native_receivers_preserves_every_reference_permission() {
    for outer_mutable in [false, true] {
        for inner_mutable in [false, true] {
            let source = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
            source.borrow_mut().initialize(Value::from(native_i32(42)));
            let inner = Rc::new(ReferenceValue::new_storage(source, inner_mutable));
            let nested = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
            nested.borrow_mut().initialize(Value::from_reference(inner));
            let outer =
                Value::from_reference(Rc::new(ReferenceValue::new_storage(nested, outer_mutable)));
            let resolved = receiver_reference(&outer).unwrap();
            let resolved = resolved.as_reference().unwrap();
            assert_eq!(resolved.mutable, outer_mutable && inner_mutable);
        }
    }
}
