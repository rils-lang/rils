use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    Value,
    environment::StorageSlot,
    runtime_builtins::{NativeCallError, NativeOwnedContext, call_native_context_owned_symbol},
    value::{ReferenceValue, native_i32},
};

fn setup(source: &str) -> (Rc<RefCell<StorageSlot>>, Value) {
    let value = rils_runtime::eval_value(source).unwrap();
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    slot.borrow_mut().initialize(value);
    let reference = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot.clone(), true)));
    (slot, reference)
}

fn snapshot(slot: &Rc<RefCell<StorageSlot>>, map: bool) -> Vec<i32> {
    slot.borrow()
        .with_value(|value| {
            value.with_native_view(|view| {
                (0..view.sequence_len()?)
                    .map(|index| {
                        let item = view.sequence_item(index)?;
                        let item = if map { item.field(0)? } else { item };
                        item.with_rust::<i32, _>(|value| *value)
                    })
                    .collect::<Result<Vec<_>, String>>()
            })?
        })
        .unwrap()
}

#[test]
fn failed_comparisons_leave_ordered_storage_unchanged() {
    for (owner, method, source, map, inputs) in [
        (
            "BTreeSet",
            "insert",
            include_str!("fixtures/ordered_atomicity/set.rils"),
            false,
            vec![9],
        ),
        (
            "BTreeMap",
            "insert",
            include_str!("fixtures/ordered_atomicity/map.rils"),
            true,
            vec![9, 90],
        ),
        (
            "BinaryHeap",
            "push",
            include_str!("fixtures/ordered_atomicity/heap.rils"),
            false,
            vec![9],
        ),
        (
            "BinaryHeap",
            "pop",
            include_str!("fixtures/ordered_atomicity/heap.rils"),
            false,
            vec![],
        ),
    ] {
        let (slot, reference) = setup(source);
        let before = snapshot(&slot, map);
        let symbol = rils_builtins::builtin_member(owner, method)
            .unwrap()
            .native_symbol
            .unwrap();
        let mut arguments = vec![reference];
        arguments.extend(
            inputs
                .into_iter()
                .map(|value| Value::from(native_i32(value))),
        );
        let result = call_native_context_owned_symbol(
            symbol,
            arguments,
            &NativeOwnedContext::default(),
            &mut |_, _, _, _| Err::<Option<Value>, _>("comparison failure"),
        )
        .expect("declared contextual operation");
        assert!(
            matches!(result, Err(NativeCallError::Callback("comparison failure"))),
            "{owner}::{method}: {result:?}"
        );
        assert_eq!(snapshot(&slot, map), before, "{owner}::{method}");
    }
}

#[test]
fn reentrant_structural_mutation_is_rejected_without_changing_the_set() {
    let (slot, reference) = setup(include_str!("fixtures/ordered_atomicity/set.rils"));
    let before = snapshot(&slot, false);
    let symbol = rils_builtins::builtin_member("BTreeSet", "insert")
        .unwrap()
        .native_symbol
        .unwrap();
    let nested_reference = reference.clone();
    let result = call_native_context_owned_symbol(
        symbol,
        vec![reference, Value::from(native_i32(9))],
        &NativeOwnedContext::default(),
        &mut |_, _, _, _| {
            let nested = call_native_context_owned_symbol(
                symbol,
                vec![nested_reference.clone(), Value::from(native_i32(8))],
                &NativeOwnedContext::default(),
                &mut |_, _, _, _| Ok::<Option<Value>, String>(None),
            )
            .unwrap();
            assert!(nested.is_err(), "reentrant structural mutation succeeded");
            Err::<Option<Value>, _>("nested mutation rejected")
        },
    )
    .unwrap();
    assert!(matches!(
        result,
        Err(NativeCallError::Callback("nested mutation rejected"))
    ));
    assert_eq!(snapshot(&slot, false), before);
}

#[test]
fn heap_matches_rust_and_preserves_storage_while_borrowed() {
    for input in [
        vec![],
        vec![1],
        vec![2, 1, 2, -1, i32::MAX, i32::MIN],
        (0..32).collect(),
    ] {
        let (slot, reference) = setup(include_str!("fixtures/ordered_atomicity/empty_heap.rils"));
        let mut expected = std::collections::BinaryHeap::new();
        let call = |method: &str, values: Vec<Value>| {
            let symbol = rils_builtins::builtin_member("BinaryHeap", method)
                .unwrap()
                .native_symbol
                .unwrap();
            let mut arguments = vec![reference.clone()];
            arguments.extend(values);
            call_native_context_owned_symbol(
                symbol,
                arguments,
                &NativeOwnedContext::default(),
                &mut |_, _, _, _| Ok::<Option<Value>, String>(None),
            )
            .unwrap()
        };
        for value in input {
            call("push", vec![Value::from(native_i32(value))]).unwrap();
            expected.push(value);
        }
        let peek = call("peek_cloned", vec![]).unwrap();
        let peek = rils_execution::value::dynamic_option::take_owned(peek).unwrap();
        assert_eq!(
            peek.map(|value| value.get_cloned::<i32>().unwrap()),
            expected.peek().copied()
        );
        let ledger = slot
            .borrow()
            .with_value(|value| value.with_native_view(|view| view.sequence_borrows()))
            .unwrap()
            .unwrap();
        let lease = ledger.begin_iteration().unwrap();
        let before = snapshot(&slot, false);
        assert!(call("push", vec![Value::from(native_i32(100))]).is_err());
        if !expected.is_empty() {
            assert!(call("pop", vec![]).is_err());
        }
        assert_eq!(snapshot(&slot, false), before);
        drop(lease);
        while let Some(value) = expected.pop() {
            let actual = call("pop", vec![]).unwrap();
            let actual = rils_execution::value::dynamic_option::take_owned(actual)
                .unwrap()
                .unwrap();
            assert_eq!(actual.get_cloned::<i32>(), Ok(value));
        }
        let empty = call("pop", vec![]).unwrap();
        assert!(
            rils_execution::value::dynamic_option::take_owned(empty)
                .unwrap()
                .is_none()
        );
    }
}
