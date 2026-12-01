use std::{cell::RefCell, rc::Rc};

use rils_syntax::Type;
use rils_value::{
    DynamicLayout, DynamicPathStep as Step, DynamicProjection, DynamicSlot, DynamicValue,
    SequenceBorrowLedger,
};

fn number(value: i32) -> DynamicValue {
    DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), value).unwrap()
}

fn read(slot: &DynamicSlot) -> i32 {
    slot.with(|value| value.with_rust::<i32, _>(|value| *value))
        .unwrap()
        .unwrap()
}

#[test]
fn root_references_share_one_place_and_multiple_mutable_leases_are_allowed() {
    let slot = DynamicSlot::new(number(1)).unwrap();
    let shared = slot.project(false).unwrap();
    let first = slot.project(true).unwrap();
    let second = slot.project(true).unwrap();
    assert!(!shared.is_mutable());
    assert!(first.is_mutable());
    assert!(second.is_mutable());
    assert!(slot.replace(number(2)).is_err());
    assert_eq!(read(&slot), 1);

    let (owner, path, first_lease) = first.into_parts();
    let (other, other_path, second_lease) = second.into_parts();
    assert!(owner.same_storage(&other));
    assert!(path.is_empty());
    let previous = owner
        .with_mut(|value| value.replace_path_reference(&path, number(3)))
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(previous.with::<i32, _>(|value| *value), Ok(1));
    assert_eq!(previous.has_active_references(), Ok(false));
    assert_eq!(
        other.with(|value| value.with_path::<i32, _>(&other_path, |value| *value)),
        Ok(Ok(3))
    );
    assert_eq!(read(&slot), 3);
    assert!(slot.replace(number(4)).is_err());
    drop(first_lease);
    drop(second_lease);
    assert!(slot.replace(number(4)).is_err());
    drop(shared);
    let previous = slot.replace(number(4)).unwrap();
    assert_eq!(previous.with::<i32, _>(|value| *value), Ok(3));
    assert_eq!(read(&slot), 4);
    assert_eq!(slot.copy().unwrap().with::<i32, _>(|value| *value), Ok(4));
}

struct Probe {
    id: usize,
    drops: Rc<RefCell<Vec<usize>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.borrow_mut().push(self.id);
    }
}

fn probe(id: usize, drops: &Rc<RefCell<Vec<usize>>>) -> DynamicValue {
    DynamicValue::from_rust(
        DynamicLayout::of::<Probe>(Type::named("Probe")),
        Probe {
            id,
            drops: drops.clone(),
        },
    )
    .unwrap()
}

#[test]
fn non_copy_values_move_once_and_failed_writes_keep_the_original_owner() {
    let drops = Rc::new(RefCell::new(Vec::new()));
    let slot = DynamicSlot::new(probe(1, &drops)).unwrap();
    assert!(slot.copy().is_err());
    assert!(slot.replace(number(0)).is_err());
    assert!(drops.borrow().is_empty());
    let projection = slot.project(true).unwrap();
    assert!(slot.replace(probe(2, &drops)).is_err());
    assert_eq!(*drops.borrow(), [2]);

    let (owner, path, lease) = projection.into_parts();
    let previous = owner
        .with_mut(|value| value.replace_path_reference(&path, probe(3, &drops)))
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(previous.with::<Probe, _>(|value| value.id), Ok(1));
    drop(previous);
    assert_eq!(*drops.borrow(), [2, 1]);
    drop(slot);
    assert_eq!(
        owner.with(|value| value.with::<Probe, _>(|value| value.id)),
        Ok(Ok(3))
    );
    assert_eq!(*drops.borrow(), [2, 1]);
    drop(lease);
    drop(owner);
    assert_eq!(*drops.borrow(), [2, 1, 3]);
}

fn pair() -> DynamicValue {
    let layout = DynamicLayout::record(
        Type::named("Pair"),
        vec![
            ("first".into(), number(0).layout_handle()),
            ("second".into(), number(0).layout_handle()),
        ],
    )
    .unwrap();
    DynamicValue::record(layout, vec![number(1), number(2)]).unwrap()
}

#[test]
fn descendant_projections_block_parent_writes_but_allow_sibling_and_same_place_writes() {
    let slot = DynamicSlot::new(pair()).unwrap();
    let (owner, _, root_lease) = slot.project(true).unwrap().into_parts();
    let first = DynamicProjection::new(owner.clone(), vec![Step::Field(0)], true).unwrap();
    let second = DynamicProjection::new(owner.clone(), vec![Step::Field(0)], true).unwrap();
    assert!(
        owner
            .with_mut(|value| value.replace_path_reference(&[], pair()))
            .unwrap()
            .is_err()
    );
    for (index, next) in [(0, 3), (1, 4)] {
        owner
            .with_mut(|value| value.replace_path_reference(&[Step::Field(index)], number(next)))
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        owner.with(|value| value.with_path::<i32, _>(&[Step::Field(0)], |value| *value)),
        Ok(Ok(3))
    );
    drop(first);
    assert!(slot.replace(pair()).is_err());
    drop(second);
    let previous = owner
        .with_mut(|value| value.replace_path_reference(&[], pair()))
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(previous.has_active_references(), Ok(false));
    assert!(slot.replace(pair()).is_err());
    drop(root_lease);
    slot.replace(pair()).unwrap();
}

fn nested_sequence(shape: usize) -> (DynamicValue, Rc<SequenceBorrowLedger>) {
    let layout = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::named("Items"),
        number(0).layout_handle(),
    );
    let sequence = DynamicValue::sequence(layout, vec![number(1)]).unwrap();
    let ledger = sequence.sequence_borrows().unwrap();
    let value = match shape {
        0 => sequence,
        1 => {
            let layout = DynamicLayout::option(sequence.layout_handle()).unwrap();
            DynamicValue::some(layout, sequence).unwrap()
        }
        2 => {
            let layout = DynamicLayout::variant(
                Type::named("Choice"),
                vec![number(0).layout_handle(), sequence.layout_handle()],
            )
            .unwrap();
            DynamicValue::variant(layout, 1, sequence).unwrap()
        }
        3 => {
            let layout = DynamicLayout::record(
                Type::named("Holder"),
                vec![("items".into(), sequence.layout_handle())],
            )
            .unwrap();
            DynamicValue::record(layout, vec![sequence]).unwrap()
        }
        4 => {
            let layout = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
                Type::named("Nested"),
                sequence.layout_handle(),
            );
            DynamicValue::sequence(layout, vec![sequence]).unwrap()
        }
        _ => unreachable!(),
    };
    (value, ledger)
}

#[test]
fn independent_element_and_iterator_leases_protect_all_structural_compositions() {
    for shape in 0..5 {
        let (value, ledger) = nested_sequence(shape);
        let slot = DynamicSlot::new(value).unwrap();
        let (owner, _, root_lease) = slot.project(true).unwrap().into_parts();
        for iteration in [false, true] {
            let lease: Box<dyn std::any::Any> = if iteration {
                Box::new(ledger.begin_iteration().unwrap())
            } else {
                Box::new(ledger.reference(0).unwrap())
            };
            assert_eq!(
                owner.with(DynamicValue::has_active_references),
                Ok(Ok(true))
            );
            assert!(slot.replace(nested_sequence(shape).0).is_err());
            assert!(
                owner
                    .with_mut(|value| {
                        value.replace_path_reference(&[], nested_sequence(shape).0)
                    })
                    .unwrap()
                    .is_err(),
                "shape {shape}, iterator {iteration}"
            );
            drop(lease);
            assert!(!ledger.has_active());
        }
        owner
            .with_mut(|value| value.replace_path_reference(&[], nested_sequence(shape).0))
            .unwrap()
            .unwrap();
        drop(root_lease);
        slot.replace(nested_sequence(shape).0).unwrap();
    }
}

#[test]
fn referenced_inputs_are_not_transferred_into_slots_or_replacement_storage() {
    for shape in 0..5 {
        let (value, ledger) = nested_sequence(shape);
        let lease = ledger.reference(0).unwrap();
        assert!(DynamicSlot::new(value).is_err());
        drop(lease);

        let slot = DynamicSlot::new(nested_sequence(shape).0).unwrap();
        let (candidate, ledger) = nested_sequence(shape);
        let lease = ledger.begin_iteration().unwrap();
        assert!(slot.replace(candidate).is_err());
        drop(lease);
        slot.replace(nested_sequence(shape).0).unwrap();
    }
    let slot = DynamicSlot::new(number(1)).unwrap();
    let candidate = number(2);
    let lease = candidate.reference_path(&[]).unwrap();
    assert!(slot.replace(candidate).is_err());
    assert_eq!(read(&slot), 1);
    drop(lease);
}

#[test]
fn invalid_projection_and_unwinding_do_not_leave_a_lease() {
    let (value, ledger) = nested_sequence(0);
    let slot = DynamicSlot::new(value).unwrap();
    let (owner, _, root_lease) = slot.project(true).unwrap().into_parts();
    drop(root_lease);
    assert!(
        DynamicProjection::new(owner.clone(), vec![Step::Index(0), Step::Field(0)], true).is_err()
    );
    assert!(!ledger.has_active());
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _projection =
            DynamicProjection::new(owner.clone(), vec![Step::Index(0)], true).unwrap();
        assert!(ledger.has_active());
        panic!("caller aborted");
    }));
    assert!(failure.is_err());
    assert!(!ledger.has_active());
    assert_eq!(
        owner.with(DynamicValue::has_active_references),
        Ok(Ok(false))
    );
    slot.replace(nested_sequence(0).0).unwrap();
}

#[test]
fn releasing_a_projection_never_borrows_the_payload_and_conflicts_return_errors() {
    let slot = DynamicSlot::new(number(1)).unwrap();
    let first = slot.project(true).unwrap();
    let second = slot.project(true).unwrap();
    let (owner, _, lease) = first.into_parts();
    owner
        .with_mut(|_| {
            drop(second);
            drop(lease);
            assert!(slot.project(false).is_err());
            assert!(slot.copy().is_err());
            assert!(slot.replace(number(2)).is_err());
        })
        .unwrap();
    assert_eq!(
        owner.with(DynamicValue::has_active_references),
        Ok(Ok(false))
    );
    assert_eq!(read(&slot), 1);
    slot.replace(number(2)).unwrap();
    assert_eq!(read(&slot), 2);
}
