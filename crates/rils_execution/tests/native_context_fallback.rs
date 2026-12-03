use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{call_native_symbol, publish_native},
    value::ReferenceValue,
};
use rils_stdlib::stdlib::fmt::{FormatterBuffer, context::native_formatter};
use rils_value::{DynamicLayout, DynamicValue};

fn symbol(owner: &str, method: &str) -> &'static str {
    rils_builtins::builtin_member(owner, method)
        .unwrap()
        .native_symbol
        .unwrap()
}

fn record() -> DynamicValue {
    let leaf = DynamicLayout::copy_of::<i32>(Type::I32);
    let layout = DynamicLayout::record(
        Type::named("Unregistered"),
        vec![("item".into(), leaf.clone())],
    )
    .unwrap();
    DynamicValue::record(layout, vec![DynamicValue::from_rust(leaf, 42i32).unwrap()]).unwrap()
}

#[test]
fn declared_receiver_callback_falls_back_for_native_values() {
    let clone = symbol("Clone", "clone");
    let scalar = Value::from(rils_execution::value::native_i32(42));
    let copied = call_native_symbol(clone, &[scalar]).unwrap().unwrap();
    assert_eq!(copied.get_cloned::<i32>(), Ok(42));

    let leaf = DynamicLayout::copy_of::<i32>(Type::I32);
    let option = DynamicLayout::option(leaf.clone()).unwrap();
    let original = publish_native(
        DynamicValue::some(option, DynamicValue::from_rust(leaf, 42i32).unwrap()).unwrap(),
    )
    .unwrap();
    let copied = call_native_symbol(clone, &[original]).unwrap().unwrap();
    assert_eq!(
        copied
            .with_native_view(|view| view.option_item()?.with_rust::<i32, _>(|value| *value))
            .unwrap()
            .unwrap(),
        42
    );
}

#[test]
fn receiver_callback_fallback_rejects_unknown_user_layouts() {
    let clone = symbol("Clone", "clone");
    let direct = publish_native(record()).unwrap();
    let nested_record = record();
    let layout = DynamicLayout::option(nested_record.layout_handle()).unwrap();
    let nested = publish_native(DynamicValue::some(layout, nested_record).unwrap()).unwrap();
    for value in [direct, nested] {
        let error = call_native_symbol(clone, &[value]).unwrap().unwrap_err();
        assert!(
            error.contains("no declared Clone implementation"),
            "{error}"
        );
    }
}

#[test]
fn unrelated_context_still_requires_a_trait_callback() {
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    let formatter =
        publish_native(native_formatter(Rc::new(FormatterBuffer::new(false))).unwrap()).unwrap();
    slot.borrow_mut().initialize(formatter);
    let receiver = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)));
    let error = call_native_symbol(
        symbol("Formatter", "write_derived_debug"),
        &[receiver, publish_native(record()).unwrap()],
    )
    .unwrap()
    .unwrap_err();
    assert!(
        error.contains("native trait callback context is unavailable"),
        "{error}"
    );
}

#[test]
fn clone_preserves_a_single_reference_layer_and_rejects_shared_mutable_extraction() {
    let clone = symbol("Clone", "clone");
    for mutable in [false, true] {
        let target = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
        target
            .borrow_mut()
            .initialize(Value::from(rils_execution::value::native_i32(42)));
        let inner = Rc::new(ReferenceValue::new_storage(target, mutable));
        let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(false)));
        slot.borrow_mut()
            .initialize(Value::from_reference(inner.clone()));
        let outer = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, false)));
        let result = call_native_symbol(clone, &[outer]).unwrap();
        if mutable {
            let error = result.unwrap_err();
            assert!(
                error.contains("mutable reference") || error.contains("&mut i32"),
                "{error}"
            );
        } else {
            let cloned = result.unwrap();
            let cloned = cloned
                .as_reference()
                .expect("clone must preserve the reference");
            assert_eq!(cloned.read().unwrap().get_cloned::<i32>(), Ok(42));
        }

        let reference_type = Type::Reference {
            mutable,
            inner: Box::new(Type::I32),
        };
        let item_layout = if mutable {
            DynamicLayout::of::<Rc<ReferenceValue>>(reference_type)
        } else {
            DynamicLayout::copy_handle_of::<Rc<ReferenceValue>>(reference_type)
        };
        let option_layout = DynamicLayout::option(item_layout.clone()).unwrap();
        let some = publish_native(
            DynamicValue::some(
                option_layout.clone(),
                DynamicValue::from_rust(item_layout, inner).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let result = call_native_symbol(clone, &[some]).unwrap();
        if mutable {
            let error = result.unwrap_err();
            assert!(
                error.contains("mutable reference") || error.contains("&mut i32"),
                "{error}"
            );
        } else {
            let cloned = result.unwrap();
            assert_eq!(
                cloned
                    .with_native_view(|view| {
                        view.option_item()?
                            .with_rust::<Rc<ReferenceValue>, _>(|reference| {
                                reference.read().unwrap().get_cloned::<i32>().unwrap()
                            })
                    })
                    .unwrap()
                    .unwrap(),
                42
            );
        }

        // Inactive payloads do not expose a mutable reference.
        let none = publish_native(DynamicValue::none(option_layout).unwrap()).unwrap();
        assert!(call_native_symbol(clone, &[none]).unwrap().is_ok());
    }
}
