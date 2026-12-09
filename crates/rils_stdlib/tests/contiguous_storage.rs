use std::{cell::Cell, rc::Rc};

use rils_stdlib::storage::{
    Contiguous, EntrySchema, EntryShape, MutableAccess, SequenceMutation, SequenceStorage,
    SequenceTransfer,
};
use rils_syntax::Type;
use rils_value::{
    DynamicLayout, DynamicValue, DynamicValueMut, DynamicValueRef, OwnedElements, SequenceBackend,
    SequenceBorrowLedger,
};

fn item() -> Rc<DynamicLayout> {
    DynamicLayout::copy_of::<i32>(Type::I32)
}
fn number(layout: &Rc<DynamicLayout>, n: i32) -> DynamicValue {
    DynamicValue::from_rust(layout.clone(), n).unwrap()
}
fn values(value: &DynamicValue) -> Vec<i32> {
    (0..value.sequence_len().unwrap())
        .map(|index| {
            value
                .with_sequence_item(index, |item| item.with_rust::<i32, _>(|n| *n))
                .unwrap()
                .unwrap()
        })
        .collect()
}

#[test]
fn mixed_mutations_match_owned_vector_order_and_keep_compact_payloads() {
    let item = item();
    let layout = DynamicLayout::sequence::<Contiguous>(Type::named("Buffer"), item.clone());
    let mut value = DynamicValue::sequence(layout, vec![]).unwrap();
    let mut expected = Vec::new();
    let mut seed = 17u32;
    for n in 0..400i32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        match seed % 5 {
            0 | 1 => {
                let index = seed as usize % (expected.len() + 1);
                expected.insert(index, n);
                value.insert_sequence_item(index, number(&item, n)).unwrap();
            }
            2 if !expected.is_empty() => {
                let index = seed as usize % expected.len();
                assert_eq!(
                    value
                        .take_sequence_item(index)
                        .unwrap()
                        .into_rust::<i32>()
                        .ok(),
                    Some(expected.remove(index))
                );
            }
            3 if !expected.is_empty() => {
                let index = seed as usize % expected.len();
                assert_eq!(
                    value
                        .swap_remove_sequence_item(index)
                        .unwrap()
                        .into_rust::<i32>()
                        .ok(),
                    Some(expected.swap_remove(index))
                );
            }
            4 if !expected.is_empty() => {
                let index = seed as usize % expected.len();
                expected.swap(0, index);
                value.swap_sequence_items(0, index).unwrap();
            }
            _ => {
                expected.push(n);
                value.push_sequence_item(number(&item, n)).unwrap();
            }
        }
        assert_eq!(values(&value), expected);
        value
            .view_mut()
            .with_sequence_backend::<Contiguous, _>(|storage| {
                assert_eq!(storage.allocated_bytes(), storage.capacity() * 4);
                Ok(())
            })
            .unwrap();
    }
    let mut cursor = value.drain_sequence().unwrap();
    assert_eq!(value.sequence_len(), Ok(0));
    for n in expected {
        assert_eq!(
            cursor.next().unwrap().unwrap().into_rust::<i32>().ok(),
            Some(n)
        );
    }
    assert!(cursor.next().is_none());
}

thread_local! {
    static WRITES: Cell<usize> = const { Cell::new(0) };
    static READS: Cell<usize> = const { Cell::new(0) };
    static REJECT_INSERT: Cell<Option<usize>> = const { Cell::new(None) };
}

#[repr(transparent)]
struct Selected(Contiguous);

// SAFETY: access and ownership are delegated to the same checked contiguous header.
unsafe impl SequenceBackend for Selected {
    fn build(
        layout: &DynamicLayout,
        input: &mut dyn Iterator<Item = Result<DynamicValue, String>>,
    ) -> Result<Self, String> {
        Contiguous::build(layout, input).map(Self)
    }
    fn len(&self) -> usize {
        self.0.len()
    }
    fn item(&self, index: usize) -> Result<DynamicValueRef<'_>, String> {
        READS.set(READS.get() + 1);
        self.0.item(index)
    }
    fn item_mut(&mut self, index: usize) -> Result<DynamicValueMut<'_>, String> {
        self.0.item_mut(index)
    }
    fn borrows(&self) -> Rc<SequenceBorrowLedger> {
        self.0.borrows()
    }
    fn drain(&mut self) -> Result<OwnedElements, String> {
        self.0.drain()
    }
}
impl SequenceStorage for Selected {
    fn insert(&mut self, index: usize, value: DynamicValue) -> Result<(), String> {
        if REJECT_INSERT.get() == Some(index) {
            REJECT_INSERT.set(None);
            return Err("injected insert failure".into());
        }
        WRITES.with(|n| n.set(n.get() + 1));
        self.0.insert(index, value)
    }
    fn remove(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.0.remove(index)
    }
    fn swap_remove(&mut self, index: usize) -> Result<DynamicValue, String> {
        self.0.swap_remove(index)
    }
    fn truncate(&mut self, length: usize) -> Result<(), String> {
        self.0.truncate(length)
    }
    fn swap(&mut self, left: usize, right: usize) -> Result<(), String> {
        self.0.swap(left, right)
    }
    fn reserve(&mut self, additional: usize) -> Result<(), String> {
        self.0.reserve(additional)
    }
}

#[test]
fn distinct_leaf_types_visit_late_active_fields_and_skip_repeated_rows() {
    let integer = item();
    let flag = DynamicLayout::copy_of::<bool>(Type::Bool);
    let optional = DynamicLayout::option(integer.clone()).unwrap();
    let row = DynamicLayout::record(
        Type::named("Reading"),
        vec![
            ("flag".into(), flag.clone()),
            ("value".into(), optional.clone()),
        ],
    )
    .unwrap();
    let layout = DynamicLayout::sequence::<Selected>(Type::named("Buffer"), row.clone());
    let discover = |length, present| {
        let entries = (0..length)
            .map(|i| {
                let value = if Some(i) == present {
                    DynamicValue::some(optional.clone(), number(&integer, 19)).unwrap()
                } else {
                    DynamicValue::none(optional.clone()).unwrap()
                };
                DynamicValue::record(
                    row.clone(),
                    vec![DynamicValue::from_rust(flag.clone(), true).unwrap(), value],
                )
                .unwrap()
            })
            .collect();
        let value = DynamicValue::sequence(layout.clone(), entries).unwrap();
        READS.set(0);
        let mut types = Vec::new();
        value
            .view()
            .visit_leaf_types(|ty| {
                types.push(ty.clone());
                Ok(())
            })
            .unwrap();
        (types, READS.get())
    };
    assert_eq!(discover(0, None), (vec![], 0));
    assert_eq!(discover(8, None).0, [Type::Bool]);
    let (seen, reads) = discover(8, Some(3));
    assert_eq!(seen, [Type::Bool, Type::I32]);
    assert_eq!(discover(256, Some(3)), (seen, reads));
}

#[test]
fn failed_extend_observes_only_the_committed_prefix() {
    use rils_stdlib::storage::SequenceExtend;
    let item = item();
    let ty = Type::Named {
        name: "Buffer".into(),
        arguments: vec![Type::I32],
    };
    let layout = DynamicLayout::sequence::<Selected>(ty, item.clone());
    let schema = EntrySchema {
        target: None,
        owner: "Buffer",
        parameters: 1,
        entry: EntryShape::Parameter(0),
    };
    let mut target = DynamicValue::sequence(layout.clone(), vec![]).unwrap();
    let mut source =
        DynamicValue::sequence(layout, (1..=4).map(|n| number(&item, n)).collect()).unwrap();
    let observed = std::cell::RefCell::new(Vec::new());
    let record = |value: DynamicValueRef<'_>| {
        observed
            .borrow_mut()
            .push(value.with_rust::<i32, _>(|n| *n)?);
        Ok(())
    };
    REJECT_INSERT.set(Some(2));
    let source = MutableAccess::<Selected>::new(source.view_mut(), &schema).unwrap();
    let error = MutableAccess::<Selected>::new(target.view_mut(), &schema)
        .unwrap()
        .after_insert(&record)
        .extend(source)
        .unwrap_err();
    assert_eq!(error, "injected insert failure");
    assert_eq!(observed.into_inner(), [1, 2]);
    assert_eq!(values(&target), [1, 2]);
}

#[test]
fn declaration_selected_backend_controls_mutations_and_layout_compatibility() {
    let item = item();
    let ty = Type::Named {
        name: "Buffer".into(),
        arguments: vec![Type::I32],
    };
    let layout = DynamicLayout::sequence::<Selected>(ty.clone(), item.clone());
    let other = DynamicLayout::sequence::<Contiguous>(ty, item.clone());
    assert_eq!(layout.layout(), other.layout());
    assert!(!layout.compatible_with(&other));
    let schema = EntrySchema {
        target: None,
        owner: "Buffer",
        parameters: 1,
        entry: EntryShape::Parameter(0),
    };
    let mut value = DynamicValue::sequence(layout.clone(), vec![]).unwrap();
    WRITES.with(|n| n.set(0));
    let mut access = MutableAccess::<Selected>::new(value.view_mut(), &schema).unwrap();
    access.push(number(&item, 42)).unwrap();
    assert_eq!(WRITES.with(Cell::get), 1);
    assert_eq!(values(&value), [42]);
    assert!(
        value
            .view_mut()
            .with_sequence_backend::<Contiguous, _>(|_| Ok(()))
            .is_err()
    );
    let same = DynamicLayout::sequence::<Selected>(layout.rils_type().clone(), item);
    assert!(layout.compatible_with(&same));
}

struct Probe(Rc<Cell<usize>>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn failed_stream_construction_drops_only_completed_elements() {
    let drops = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let layout = DynamicLayout::sequence::<Contiguous>(Type::named("Buffer"), item.clone());
    let input = (0..4).map(|index| {
        if index == 3 {
            Err("input failure".into())
        } else {
            DynamicValue::from_rust(item.clone(), Probe(drops.clone()))
        }
    });
    assert!(DynamicValue::sequence_from_elements(layout, input).is_err());
    assert_eq!(drops.get(), 3);
}

#[test]
fn leased_elements_block_growth_and_release_independently() {
    let item = item();
    let layout = DynamicLayout::sequence::<Contiguous>(Type::named("Buffer"), item.clone());
    let mut value = DynamicValue::sequence(layout, vec![number(&item, 1)]).unwrap();
    let ledger = value.sequence_borrows().unwrap();
    let first = ledger.reference(0).unwrap();
    let second = ledger.reference(0).unwrap();
    assert!(value.push_sequence_item(number(&item, 2)).is_err());
    drop(first);
    assert!(value.push_sequence_item(number(&item, 2)).is_err());
    drop(second);
    value.push_sequence_item(number(&item, 2)).unwrap();
    assert_eq!(values(&value), [1, 2]);
}

#[test]
fn failed_insert_validates_inputs_before_shifting_existing_elements() {
    let item = item();
    let optional = DynamicLayout::option(item.clone()).unwrap();
    let layout = DynamicLayout::sequence::<Contiguous>(Type::named("Buffer"), optional.clone());
    let mut value = DynamicValue::sequence(
        layout,
        vec![
            DynamicValue::some(optional.clone(), number(&item, 10)).unwrap(),
            DynamicValue::some(optional.clone(), number(&item, 20)).unwrap(),
        ],
    )
    .unwrap();
    let mut moved = DynamicValue::some(optional, number(&item, 30)).unwrap();
    drop(moved.take_active_payload().unwrap());
    assert!(value.insert_sequence_item(0, moved).is_err());
    assert!(value.insert_sequence_item(1, number(&item, 99)).is_err());
    assert_eq!(value.sequence_len(), Ok(2));
    for (index, expected) in [10, 20].into_iter().enumerate() {
        assert_eq!(
            value
                .with_sequence_item(index, |view| {
                    view.option_item()?.with_rust::<i32, _>(|n| *n)
                })
                .unwrap(),
            Ok(expected)
        );
    }
}
