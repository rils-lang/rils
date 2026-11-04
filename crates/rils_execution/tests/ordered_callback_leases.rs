use std::{cell::RefCell, rc::Rc};

use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{
        NativeCallError, NativeOwnedContext, call_native_context_owned_symbol, call_native_symbol,
        publish_native,
    },
    value::ReferenceValue,
};
use rils_value::{DynamicLayout, DynamicValue, SequenceBorrowLedger};

fn set(values: &[i32]) -> (Value, Rc<SequenceBorrowLedger>) {
    let item = DynamicLayout::copy_of::<i32>(Type::I32);
    let layout = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "BTreeSet".into(),
            arguments: vec![Type::I32],
        },
        item.clone(),
    );
    let payload = DynamicValue::sequence(
        layout,
        values
            .iter()
            .map(|value| DynamicValue::from_rust(item.clone(), *value).unwrap())
            .collect(),
    )
    .unwrap();
    let ledger = payload.sequence_borrows().unwrap();
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    slot.borrow_mut()
        .initialize(publish_native(payload).unwrap());
    (
        Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true))),
        ledger,
    )
}

#[test]
fn set_algebra_leases_both_inputs_until_a_callback_failure() {
    let (left, left_ledger) = set(&[1, 2]);
    let (right, right_ledger) = set(&[1, 3]);
    let symbol = rils_builtins::builtin_member("BTreeSet", "union")
        .unwrap()
        .native_symbol
        .unwrap();
    let clear = rils_builtins::builtin_member("BTreeSet", "clear")
        .unwrap()
        .native_symbol
        .unwrap();
    let aliases = [left.clone(), right.clone()];
    let mut invoked = false;
    let result = call_native_context_owned_symbol(
        symbol,
        vec![left, right],
        &NativeOwnedContext::default(),
        &mut |_, _, _, _| {
            invoked = true;
            for ledger in [&left_ledger, &right_ledger] {
                assert!(ledger.check_structural_mutation().is_err());
                // Index 1 is not the compared element, so an element-only lease
                // cannot protect the rest of the snapshot.
                assert!(ledger.check_element_write(1).is_err());
            }
            for alias in &aliases {
                assert!(
                    call_native_symbol(clear, std::slice::from_ref(alias))
                        .unwrap()
                        .is_err()
                );
            }
            Err::<Option<Value>, usize>(73)
        },
    )
    .unwrap();
    assert!(invoked);
    assert!(matches!(result, Err(NativeCallError::Callback(73))));
    for ledger in [&left_ledger, &right_ledger] {
        assert!(ledger.check_structural_mutation().is_ok());
        assert!(ledger.check_element_write(1).is_ok());
    }
    for alias in aliases {
        call_native_symbol(clear, &[alias]).unwrap().unwrap();
    }
}
