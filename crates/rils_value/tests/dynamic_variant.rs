use std::{cell::Cell, rc::Rc};

use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

struct DropProbe(Rc<Cell<usize>>);

impl Drop for DropProbe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn compact_optional_layout_supports_checked_variant_construction() {
    let dropped = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<DropProbe>(Type::named("Probe"));
    let layout = DynamicLayout::option(item.clone()).unwrap();
    assert!(layout.variant_payload_layout(2).is_none());
    let empty = DynamicValue::from_rust(layout.variant_payload_layout(0).unwrap(), ()).unwrap();
    assert!(
        !DynamicValue::variant(layout.clone(), 0, empty)
            .unwrap()
            .is_some()
            .unwrap()
    );
    for index in [0, 1, 2] {
        let payload = DynamicValue::from_rust(item.clone(), DropProbe(dropped.clone())).unwrap();
        let value = DynamicValue::variant(layout.clone(), index, payload);
        if index == 1 {
            let value = value.unwrap();
            assert!(value.is_some().unwrap());
            assert_eq!(dropped.get(), 1);
            drop(value);
        } else {
            assert!(value.is_err());
        }
    }
    assert_eq!(dropped.get(), 3);
    let wrong = DynamicValue::from_rust(DynamicLayout::copy_of::<bool>(Type::Bool), true).unwrap();
    assert!(DynamicValue::variant(layout, 1, wrong).is_err());
}

#[test]
fn nested_variant_moves_its_payload_once() {
    let dropped = Rc::new(Cell::new(0));
    let unit = DynamicLayout::copy_of::<()>(Type::Unit);
    let probe_type = Type::named("Probe");
    let probe = DynamicLayout::of::<DropProbe>(probe_type.clone());
    let result_type = Type::Result(Box::new(Type::Unit), Box::new(probe_type));
    let result = DynamicLayout::variant(result_type.clone(), vec![unit, probe.clone()]).unwrap();
    let record =
        DynamicLayout::record(Type::named("Holder"), vec![("item".into(), result.clone())])
            .unwrap();
    let payload = DynamicValue::from_rust(probe, DropProbe(dropped.clone())).unwrap();
    let variant = DynamicValue::variant(result, 1, payload).unwrap();
    let mut value = DynamicValue::record(record, vec![variant]).unwrap();
    assert_eq!(dropped.get(), 0);
    let (index, payload) = value.take_field(0).unwrap().take_variant().unwrap();
    assert_eq!(index, 1);
    drop(value);
    assert_eq!(dropped.get(), 0);
    drop(payload);
    assert_eq!(dropped.get(), 1);
}

#[test]
fn variant_rejects_wrong_payload_and_preserves_it() {
    let unit = DynamicLayout::copy_of::<()>(Type::Unit);
    let number = DynamicLayout::copy_of::<i32>(Type::I32);
    let result = DynamicLayout::variant(
        Type::Result(Box::new(Type::Unit), Box::new(Type::I32)),
        vec![unit.clone(), number.clone()],
    )
    .unwrap();
    assert!(
        DynamicValue::variant(
            result.clone(),
            2,
            DynamicValue::from_rust(number.clone(), 1).unwrap()
        )
        .is_err()
    );
    assert!(
        DynamicValue::variant(
            result.clone(),
            0,
            DynamicValue::from_rust(number, 1).unwrap()
        )
        .is_err()
    );
    let value =
        DynamicValue::variant(result, 0, DynamicValue::from_rust(unit, ()).unwrap()).unwrap();
    assert_eq!(value.variant_index(), Ok(0));
}

#[test]
fn named_variant_layout_preserves_variant_identity() {
    let unit = DynamicLayout::copy_of::<()>(Type::Unit);
    let left = DynamicLayout::named_variant(
        Type::named("Choice"),
        vec![
            ("First".into(), unit.clone()),
            ("Second".into(), unit.clone()),
        ],
    )
    .unwrap();
    let swapped = DynamicLayout::named_variant(
        Type::named("Choice"),
        vec![("Second".into(), unit.clone()), ("First".into(), unit)],
    )
    .unwrap();
    assert_eq!(left.variant_name(1), Some("Second"));
    assert!(!left.compatible_with(&swapped));
}
