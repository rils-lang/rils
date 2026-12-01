use rils_stdlib::stdlib::collections::VecDeque;
use rils_stdlib::storage::SequenceMutation;
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

fn item(number: i32) -> DynamicValue {
    DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), number).unwrap()
}
fn empty() -> DynamicValue {
    DynamicValue::sequence(
        DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
            Type::named("Queue"),
            DynamicLayout::copy_of::<i32>(Type::I32),
        ),
        vec![],
    )
    .unwrap()
}
fn number(item: DynamicValue) -> i32 {
    item.into_rust::<i32>()
        .unwrap_or_else(|(_, error)| panic!("{error}"))
}

#[test]
fn deque_pop_preserves_end_order_and_rejects_active_borrows() {
    for back in [false, true] {
        let mut native = empty();
        for value in [1, 2, 3] {
            native.push_sequence_item(item(value)).unwrap();
        }
        let lease = native
            .sequence_borrows()
            .unwrap()
            .begin_iteration()
            .unwrap();
        assert!(pop(&mut native, back).is_err());
        drop(lease);
        for expected in if back { [3, 2, 1] } else { [1, 2, 3] } {
            assert_eq!(number(pop(&mut native, back).unwrap().unwrap()), expected);
        }
        assert!(pop(&mut native, back).unwrap().is_none());
    }
}

fn pop(value: &mut DynamicValue, back: bool) -> Result<Option<DynamicValue>, String> {
    let mut deque = VecDeque::<DynamicValue, _>::with_storage(value.view_mut());
    if back {
        deque.pop_back()
    } else {
        deque.pop_front()
    }
}
