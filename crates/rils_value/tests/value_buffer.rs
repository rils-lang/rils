use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep as Step, DynamicValue, ValueBuffer};

fn integer() -> Rc<DynamicLayout> {
    DynamicLayout::copy_of::<i32>(Type::I32)
}
fn number(layout: &Rc<DynamicLayout>, value: i32) -> DynamicValue {
    DynamicValue::from_rust(layout.clone(), value).unwrap()
}

#[test]
fn arrays_and_records_have_only_payload_and_alignment_bytes() {
    let item = integer();
    for length in [0, 1, 8, 4096] {
        let layout = DynamicLayout::array(item.clone(), length).unwrap();
        assert_eq!(layout.layout().size(), length * 4);
        assert_eq!(layout.layout().align(), 4);
        assert!(layout.record_fields().is_none());
        assert_eq!(layout.field_count(), Some(length));
        assert!(layout.array_item().unwrap().compatible_with(&item));
    }
    let pair = DynamicLayout::record(
        Type::named("Pair"),
        vec![("a".into(), item.clone()), ("b".into(), item)],
    )
    .unwrap();
    assert_eq!(pair.layout().size(), 8);
    assert_eq!(pair.record_fields().unwrap()[0].offset(), 0);
    assert_eq!(pair.record_fields().unwrap()[1].offset(), 4);
}

#[test]
fn contiguous_slots_relocate_without_wrappers_and_reject_invalid_ranges() {
    let layout = integer();
    let mut buffer = ValueBuffer::new(layout.clone(), 8).unwrap();
    for index in 0..4 {
        buffer.write(index, number(&layout, index as i32)).unwrap();
    }
    assert_eq!(buffer.allocated_bytes(), 32);
    let addresses: Vec<_> = (0..4)
        .map(|index| {
            buffer
                .view(index)
                .unwrap()
                .with_rust::<i32, _>(|value| value as *const i32 as usize)
                .unwrap()
        })
        .collect();
    assert!(addresses.windows(2).all(|pair| pair[1] - pair[0] == 4));
    assert!(buffer.move_within(0..2, 2).is_err());
    assert!(buffer.move_within(0..4, usize::MAX).is_err());
    assert!(buffer.resize_allocation(2).is_err());
    buffer.move_within(1..4, 2).unwrap();
    assert!(!buffer.is_live(1).unwrap());
    buffer.write(1, number(&layout, 9)).unwrap();
    assert_eq!(
        (0..5)
            .map(|index| buffer
                .view(index)
                .unwrap()
                .with_rust::<i32, _>(|n| *n)
                .unwrap())
            .collect::<Vec<_>>(),
        [0, 9, 1, 2, 3]
    );
    buffer.resize_allocation(32).unwrap();
    let before = buffer.allocated_bytes();
    assert!(buffer.resize_allocation(usize::MAX).is_err());
    assert_eq!(buffer.allocated_bytes(), before);
    let mut cursor = buffer.into_elements(5).unwrap();
    assert_eq!(
        cursor.next().unwrap().unwrap().into_rust::<i32>().ok(),
        Some(0)
    );
    assert_eq!(cursor.len(), 4);
    assert_eq!(
        cursor
            .map(|value| value.unwrap().into_rust::<i32>().ok().unwrap())
            .collect::<Vec<_>>(),
        [9, 1, 2, 3]
    );
}

#[repr(align(64))]
struct Aligned(Rc<Cell<usize>>);
impl Drop for Aligned {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn high_alignment_and_noncopy_partial_moves_follow_their_slots() {
    let drops = Rc::new(Cell::new(0));
    let leaf = DynamicLayout::of::<Aligned>(Type::named("Aligned"));
    let pair = DynamicLayout::record(
        Type::named("Pair"),
        vec![
            ("first".into(), leaf.clone()),
            ("second".into(), leaf.clone()),
        ],
    )
    .unwrap();
    let mut buffer = ValueBuffer::new(pair.clone(), 4).unwrap();
    for index in 0..2 {
        let children = (0..2)
            .map(|_| DynamicValue::from_rust(leaf.clone(), Aligned(drops.clone())).unwrap())
            .collect();
        buffer
            .write(index, DynamicValue::record(pair.clone(), children).unwrap())
            .unwrap();
    }
    let address = buffer
        .view(1)
        .unwrap()
        .field(1)
        .unwrap()
        .with_rust::<Aligned, _>(|value| value as *const Aligned as usize)
        .unwrap();
    assert_eq!(address % 64, 0);
    let mut moved = buffer.take(0).unwrap();
    let first = moved.take_field(0).unwrap();
    assert!(moved.view().is_partially_moved().unwrap());
    buffer.write(0, moved).unwrap();
    buffer.move_within(0..2, 1).unwrap();
    assert!(buffer.view(1).unwrap().field(0).is_err());
    assert!(buffer.view(2).unwrap().field(0).is_ok());
    buffer.swap(1, 2).unwrap();
    let mut restored = buffer.take(2).unwrap();
    restored.put_field(0, first).unwrap();
    assert!(!restored.view().is_partially_moved().unwrap());
    drop(buffer);
    assert_eq!(drops.get(), 2);
    drop(restored);
    assert_eq!(drops.get(), 4);
}

#[test]
fn buffer_rejects_referenced_inputs_without_initializing_the_destination() {
    let layout = integer();
    let mut buffer = ValueBuffer::new(layout.clone(), 1).unwrap();
    let child = number(&layout, 4);
    let lease = child.reference_path(&[]).unwrap();
    assert!(buffer.write(0, child).is_err());
    assert!(!buffer.is_live(0).unwrap());
    drop(lease);
    buffer.write(0, number(&layout, 7)).unwrap();
    assert_eq!(buffer.take(0).unwrap().into_rust::<i32>().ok(), Some(7));
}

#[test]
fn relocation_preserves_every_live_slot_for_sparse_and_overlapping_ranges() {
    const CAPACITY: usize = 5;
    let layout = integer();
    for mask in 0..(1usize << CAPACITY) {
        for start in 0..=CAPACITY {
            for end in start..=CAPACITY {
                for destination in 0..=CAPACITY - (end - start) {
                    let source = start..end;
                    let target = destination..destination + source.len();
                    let allowed = source.is_empty()
                        || source.start == destination
                        || (source.clone().all(|i| mask & (1 << i) != 0)
                            && !target
                                .clone()
                                .any(|i| !source.contains(&i) && mask & (1 << i) != 0));
                    let mut buffer = ValueBuffer::new(layout.clone(), CAPACITY).unwrap();
                    let mut expected = [None; CAPACITY];
                    for (index, slot) in expected.iter_mut().enumerate() {
                        if mask & (1 << index) != 0 {
                            *slot = Some(index as i32);
                            buffer.write(index, number(&layout, index as i32)).unwrap();
                        }
                    }
                    let result = buffer.move_within(source.clone(), destination);
                    assert_eq!(
                        result.is_ok(),
                        allowed,
                        "mask={mask}, source={source:?}, destination={destination}"
                    );
                    if allowed && source.start != destination {
                        let original = expected;
                        for index in source.clone() {
                            expected[index] = None;
                        }
                        for (offset, index) in target.enumerate() {
                            expected[index] = original[start + offset];
                        }
                    }
                    for (index, expected) in expected.iter().enumerate() {
                        let actual = buffer
                            .view(index)
                            .ok()
                            .map(|view| view.with_rust::<i32, _>(|n| *n).unwrap());
                        assert_eq!(
                            actual, *expected,
                            "mask={mask}, source={source:?}, destination={destination}, index={index}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn none_and_partial_sum_payloads_move_without_reading_inactive_bytes() {
    let item = integer();
    let record = DynamicLayout::record(
        Type::named("Pair"),
        vec![("a".into(), item.clone()), ("b".into(), item.clone())],
    )
    .unwrap();
    let option = DynamicLayout::option(record.clone()).unwrap();
    let mut buffer = ValueBuffer::new(option.clone(), 3).unwrap();
    buffer
        .write(0, DynamicValue::none(option.clone()).unwrap())
        .unwrap();
    let mut record =
        DynamicValue::record(record, vec![number(&item, 3), number(&item, 8)]).unwrap();
    drop(record.take_field(0).unwrap());
    buffer
        .write(1, DynamicValue::some(option, record).unwrap())
        .unwrap();
    buffer.move_within(0..2, 1).unwrap();
    assert!(!buffer.take(1).unwrap().is_some().unwrap());
    let mut value = buffer.take(2).unwrap();
    assert!(value.view().is_partially_moved().unwrap());
    value
        .put_path_field(&[Step::Some, Step::Field(0)], number(&item, 5))
        .unwrap();
    assert!(!value.view().is_partially_moved().unwrap());
    assert_eq!(
        value
            .take_option()
            .unwrap()
            .unwrap()
            .with_field::<i32, _>(1, |n| *n),
        Ok(8)
    );
}

struct UnwindProbe {
    index: usize,
    log: Rc<RefCell<Vec<usize>>>,
    fail: bool,
}
impl Drop for UnwindProbe {
    fn drop(&mut self) {
        self.log.borrow_mut().push(self.index);
        if self.fail {
            panic!("intentional destructor failure");
        }
    }
}

#[test]
fn an_unwinding_element_still_drops_remaining_live_slots_once() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let item = DynamicLayout::of::<UnwindProbe>(Type::named("Probe"));
    let mut buffer = ValueBuffer::new(item.clone(), 8).unwrap();
    for index in 0..3 {
        buffer
            .write(
                index,
                DynamicValue::from_rust(
                    item.clone(),
                    UnwindProbe {
                        index,
                        log: log.clone(),
                        fail: index == 1,
                    },
                )
                .unwrap(),
            )
            .unwrap();
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(buffer)));
    assert!(result.is_err());
    assert_eq!(*log.borrow(), [2, 1, 0]);
}

#[test]
fn zero_sized_elements_keep_their_own_destructor_count() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    #[repr(align(64))]
    struct Zst;
    impl Drop for Zst {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::Relaxed);
        }
    }
    let item = DynamicLayout::of::<Zst>(Type::named("Zst"));
    let mut buffer = ValueBuffer::new(item.clone(), 16).unwrap();
    for index in 0..7 {
        buffer
            .write(index, DynamicValue::from_rust(item.clone(), Zst).unwrap())
            .unwrap();
    }
    assert_eq!(buffer.allocated_bytes(), 0);
    let mut cursor = buffer.into_elements(7).unwrap();
    drop(cursor.next().unwrap().unwrap());
    assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    drop(cursor);
    assert_eq!(DROPS.load(Ordering::Relaxed), 7);
}

#[test]
fn complete_prefix_checks_distinguish_holes_partial_fields_and_unused_capacity() {
    let item = integer();
    let record = DynamicLayout::record(
        Type::named("Pair"),
        vec![("a".into(), item.clone()), ("b".into(), item.clone())],
    )
    .unwrap();
    let make_record =
        || DynamicValue::record(record.clone(), vec![number(&item, 1), number(&item, 2)]).unwrap();
    let mut buffer = ValueBuffer::new(record.clone(), 8).unwrap();
    assert!(buffer.check_complete_prefix(0).is_ok());
    assert!(buffer.check_complete_prefix(1).is_err());
    assert!(buffer.check_complete_prefix(9).is_err());
    buffer.write(1, make_record()).unwrap();
    assert!(buffer.check_complete_prefix(2).is_err());
    let mut partial = make_record();
    let field = partial.take_field(0).unwrap();
    buffer.write(0, partial).unwrap();
    assert!(buffer.check_complete_prefix(1).is_err());
    let mut restored = buffer.take(0).unwrap();
    restored.put_field(0, field).unwrap();
    buffer.write(0, restored).unwrap();
    assert!(buffer.check_complete_prefix(2).is_ok());
    assert!(buffer.check_complete_prefix(3).is_err());
    assert_eq!(buffer.into_elements(2).unwrap().count(), 2);
}
