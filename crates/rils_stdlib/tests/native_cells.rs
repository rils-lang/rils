use rils_stdlib::stdlib::cell::{Cell as RilsCell, RefCell as RilsRefCell};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicSlot, DynamicValue};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type NativeCell = RilsCell<DynamicValue, DynamicSlot>;
type NativeRefCell = RilsRefCell<DynamicValue, DynamicSlot>;

fn integer(value: i32) -> DynamicValue {
    DynamicValue::from_rust(DynamicLayout::copy_of::<i32>(Type::I32), value).unwrap()
}
fn number(value: DynamicValue) -> i32 {
    value
        .into_rust::<i32>()
        .unwrap_or_else(|(_, error)| panic!("{error}"))
}

#[test]
fn cells_preserve_values_when_layout_or_borrow_checks_fail() {
    let value = NativeCell::new(integer(7)).unwrap();
    assert_eq!(number(value.get().unwrap()), 7);
    let wrong = DynamicValue::from_rust(DynamicLayout::copy_of::<bool>(Type::Bool), true).unwrap();
    assert!(value.set(wrong).is_err());
    assert_eq!(number(value.get().unwrap()), 7);
    assert_eq!(number(value.replace(integer(8)).unwrap().finish()), 7);
    assert_eq!(number(value.get().unwrap()), 8);

    let value = NativeRefCell::new(integer(7)).unwrap();
    let shared = value.borrow().unwrap();
    let mutable = value.borrow_mut().unwrap();
    let another_mutable = value.borrow_mut().unwrap();
    assert!(!shared.is_mutable());
    assert!(mutable.is_mutable() && another_mutable.is_mutable());
    assert!(value.replace(integer(8)).is_err());
    drop(shared);
    drop(mutable);
    assert!(value.replace(integer(8)).is_err());
    drop(another_mutable);
    let wrong = DynamicValue::from_rust(DynamicLayout::copy_of::<bool>(Type::Bool), true).unwrap();
    assert!(value.replace(wrong).is_err());
    assert_eq!(number(value.replace(integer(9)).unwrap().finish()), 7);
}

struct Probe(Rc<Cell<usize>>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn replacing_non_clone_payloads_moves_and_drops_exactly_once() {
    for borrowed in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let item = || {
            DynamicValue::from_rust(
                DynamicLayout::of::<Probe>(Type::named("Probe")),
                Probe(drops.clone()),
            )
            .unwrap()
        };
        if borrowed {
            let value = NativeRefCell::new(item()).unwrap();
            let lease = value.borrow().unwrap();
            assert!(value.replace(item()).is_err());
            assert_eq!(drops.get(), 1, "rejected replacement releases its input");
            drop(lease);
            let old = value.replace(item()).unwrap().finish();
            assert_eq!(drops.get(), 1);
            drop(old);
            assert_eq!(drops.get(), 2);
            drop(value);
            assert_eq!(drops.get(), 3);
        } else {
            let value = NativeCell::new(item()).unwrap();
            assert!(value.get().is_err());
            let old = value.replace(item()).unwrap().finish();
            assert_eq!(drops.get(), 0);
            drop(old);
            assert_eq!(drops.get(), 1);
            value.set(item()).unwrap().finish();
            assert_eq!(drops.get(), 2, "set discards the replaced owner");
            drop(value);
            assert_eq!(drops.get(), 3);
        }
    }
}

struct OrderedProbe {
    event: &'static str,
    events: Rc<RefCell<Vec<&'static str>>>,
}

impl Drop for OrderedProbe {
    fn drop(&mut self) {
        self.events.borrow_mut().push(self.event);
    }
}

fn ordered_probe(event: &'static str, events: &Rc<RefCell<Vec<&'static str>>>) -> DynamicValue {
    DynamicValue::from_rust(
        DynamicLayout::of::<OrderedProbe>(Type::named("OrderedProbe")),
        OrderedProbe {
            event,
            events: events.clone(),
        },
    )
    .unwrap()
}

#[test]
fn real_cell_set_defers_the_previous_destructor_until_output_is_finished() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let value = NativeCell::new(ordered_probe("old", &events)).unwrap();
    let pending = value.set(ordered_probe("new", &events)).unwrap();
    assert!(events.borrow().is_empty());
    let storage = value.into_storage();
    assert_eq!(
        storage.with(|view| view.with_rust::<OrderedProbe, _>(|value| value.event)),
        Ok(Ok("new"))
    );
    events.borrow_mut().push("published");
    pending.finish();
    assert_eq!(*events.borrow(), ["published", "old"]);
    drop(storage);
    assert_eq!(*events.borrow(), ["published", "old", "new"]);
}

fn observe_output(value: DynamicValue) -> &'static str {
    value
        .with::<OrderedProbe, _>(|probe| {
            probe.events.borrow_mut().push("output");
            probe.event
        })
        .unwrap()
}

#[test]
fn output_callbacks_are_deferred_and_abandonment_only_drops_the_previous_owner() {
    use rils_stdlib::storage::SlotReplace;
    for finish in [false, true] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let storage = DynamicSlot::new(ordered_probe("old", &events)).unwrap();
        let pending =
            SlotReplace::replace(&storage, ordered_probe("new", &events), observe_output).unwrap();
        assert!(events.borrow().is_empty());
        if finish {
            events.borrow_mut().push("published");
            assert_eq!(pending.finish(), "old");
            assert_eq!(*events.borrow(), ["published", "output", "old"]);
        } else {
            drop(pending);
            assert_eq!(*events.borrow(), ["old"]);
        }
        drop(storage);
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| **event == "old")
                .count(),
            1
        );
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| **event == "new")
                .count(),
            1
        );
    }
}

#[test]
fn rejected_replacement_does_not_call_the_output_transform() {
    use rils_stdlib::storage::SlotReplace;
    let events = Rc::new(RefCell::new(Vec::new()));
    let storage = DynamicSlot::new(ordered_probe("old", &events)).unwrap();
    let lease = storage.project(true).unwrap();
    assert!(
        SlotReplace::replace(&storage, ordered_probe("rejected", &events), observe_output).is_err()
    );
    assert_eq!(*events.borrow(), ["rejected"]);
    drop(lease);
    drop(storage);
    assert_eq!(*events.borrow(), ["rejected", "old"]);
}

#[test]
fn rust_backends_keep_immediate_outputs_and_destructors() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let make = |event| OrderedProbe {
        event,
        events: events.clone(),
    };
    let value = RilsCell::<OrderedProbe>::new(make("old"));
    value.set(make("new"));
    assert_eq!(*events.borrow(), ["old"]);
    let previous = value.replace(make("last"));
    assert_eq!(previous.event, "new");
    drop(previous);
    drop(value);
    assert_eq!(*events.borrow(), ["old", "new", "last"]);

    let value = RilsRefCell::<i32>::new(1);
    assert_eq!(value.replace(2), 1);
    assert_eq!(*value.borrow(), 2);
}
