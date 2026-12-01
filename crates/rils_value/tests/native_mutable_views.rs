use rils_stdlib::storage::SequenceMutation;
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep as Step, DynamicValue};
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

struct Probe(Rc<Cell<usize>>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn nested(drops: &Rc<Cell<usize>>) -> (DynamicValue, Rc<DynamicLayout>, Vec<Step>) {
    let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let sequence = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![Type::named("Probe")],
        },
        item.clone(),
    );
    let optional = DynamicLayout::option(sequence.clone()).unwrap();
    let sum = DynamicLayout::variant(
        Type::Result(Box::new(optional.rils_type().clone()), Box::new(Type::Unit)),
        vec![optional.clone(), DynamicLayout::copy_of::<()>(Type::Unit)],
    )
    .unwrap();
    let outer = DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "Vec".into(),
            arguments: vec![sum.rils_type().clone()],
        },
        sum.clone(),
    );
    let record =
        DynamicLayout::record(Type::named("Holder"), vec![("items".into(), outer.clone())])
            .unwrap();
    let payload = DynamicValue::from_rust(item.clone(), Probe(drops.clone())).unwrap();
    let items = DynamicValue::sequence(sequence, vec![payload]).unwrap();
    let optional = DynamicValue::some(optional, items).unwrap();
    let sum = DynamicValue::variant(sum, 0, optional).unwrap();
    let outer = DynamicValue::sequence(outer, vec![sum]).unwrap();
    (
        DynamicValue::record(record, vec![outer]).unwrap(),
        item,
        vec![Step::Field(0), Step::Index(0), Step::Variant(0), Step::Some],
    )
}

#[test]
fn projected_mutation_keeps_ownership_in_original_bytes_on_error_and_unwind() {
    let drops = Rc::new(Cell::new(0));
    let (mut value, item, path) = nested(&drops);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut view = value.view_path_mut(&path).unwrap();
        view.push_sequence_item(DynamicValue::from_rust(item, Probe(drops.clone())).unwrap())
            .unwrap();
        assert!(view.take_sequence_item(9).is_err());
        panic!("native callback failed");
    }));
    assert!(result.is_err());
    assert_eq!(value.view_path(&path).unwrap().sequence_len(), Ok(2));
    assert_eq!(drops.get(), 0);
    let removed = value
        .view_path_mut(&path)
        .unwrap()
        .take_sequence_item(0)
        .unwrap();
    drop(value);
    assert_eq!(drops.get(), 1);
    drop(removed);
    assert_eq!(drops.get(), 2);
}

#[test]
fn projected_mutation_validates_layout_and_preserves_descendant_leases() {
    let drops = Rc::new(Cell::new(0));
    let (mut value, item, path) = nested(&drops);
    let mut element = path.clone();
    element.push(Step::Index(0));
    let first = value.reference_path(&element).unwrap();
    let second = value.reference_path(&element).unwrap();
    let mut view = value.view_path_mut(&path).unwrap();
    assert!(view.clear_sequence().is_err());
    assert!(
        view.push_sequence_item(
            DynamicValue::from_rust(item.clone(), Probe(drops.clone())).unwrap()
        )
        .is_err()
    );
    let wrong = DynamicValue::from_rust(DynamicLayout::copy_of::<bool>(Type::Bool), true).unwrap();
    assert!(view.replace_sequence_item(0, wrong).is_err());
    assert_eq!(view.sequence_len(), Ok(1));
    assert_eq!(drops.get(), 1);
    drop(first);
    drop(second);
    value
        .view_path_mut(&path)
        .unwrap()
        .clear_sequence()
        .unwrap();
    assert_eq!(drops.get(), 2);
    drop(value);
    assert_eq!(drops.get(), 2);
}

#[test]
fn mutable_views_reject_invalid_and_moved_projections() {
    let drops = Rc::new(Cell::new(0));
    let (mut value, _, _) = nested(&drops);
    for path in [
        vec![Step::Field(1)],
        vec![Step::Field(0), Step::Index(1)],
        vec![Step::Field(0), Step::Index(0), Step::Variant(1)],
    ] {
        assert!(value.view_path_mut(&path).is_err());
    }
    let items = value.take_field(0).unwrap();
    assert!(value.view_path_mut(&[Step::Field(0)]).is_err());
    assert_eq!(drops.get(), 0);
    drop(items);
    assert_eq!(drops.get(), 1);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn whole_value_replacement_retains_root_leases_and_transfers_one_destructor() {
    let drops = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let layout = DynamicLayout::option(item.clone()).unwrap();
    let mut value = DynamicValue::some(
        layout.clone(),
        DynamicValue::from_rust(item.clone(), Probe(drops.clone())).unwrap(),
    )
    .unwrap();
    let first = value.reference_path(&[]).unwrap();
    let second = value.reference_path(&[]).unwrap();
    let previous = value
        .view_mut()
        .replace_value(DynamicValue::none(layout.clone()).unwrap())
        .unwrap();
    assert!(value.has_path_references());
    assert!(!previous.has_path_references());
    assert_eq!(drops.get(), 0);
    drop(previous);
    assert_eq!(drops.get(), 1);
    let next = DynamicValue::some(
        layout.clone(),
        DynamicValue::from_rust(item.clone(), Probe(drops.clone())).unwrap(),
    )
    .unwrap();
    value.view_mut().replace_value(next).unwrap();
    let child = value.reference_path(&[Step::Some]).unwrap();
    assert!(
        value
            .view_mut()
            .replace_value(DynamicValue::none(layout.clone()).unwrap())
            .is_err()
    );
    assert!(value.view().option_is_some().unwrap());
    assert_eq!(drops.get(), 1);
    drop(child);
    let previous = value
        .view_mut()
        .replace_value(DynamicValue::none(layout).unwrap())
        .unwrap();
    drop(previous);
    assert_eq!(drops.get(), 2);
    assert!(value.has_path_references());
    drop(first);
    drop(second);
    assert!(!value.has_path_references());
}

#[test]
fn owned_edit_restores_nested_non_copy_values_on_error_and_unwind() {
    for unwind in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let (mut value, item, path) = nested(&drops);
        let first = value.reference_path(&path).unwrap();
        let second = value.reference_path(&path).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            value.view_path_mut(&path).unwrap().with_edit(|edited| {
                assert!(!edited.has_path_references());
                edited
                    .view_mut()
                    .push_sequence_item(
                        DynamicValue::from_rust(item, Probe(drops.clone())).unwrap(),
                    )
                    .unwrap();
                if unwind {
                    panic!("native method unwound after modifying its receiver");
                }
                Err::<(), _>("native method returned an error")
            })
        }));
        if unwind {
            assert!(result.is_err());
        } else {
            assert_eq!(
                result.unwrap().unwrap(),
                Err("native method returned an error")
            );
        }
        assert_eq!(value.view_path(&path).unwrap().sequence_len(), Ok(2));
        assert!(value.has_path_references());
        assert_eq!(drops.get(), 0);
        drop(first);
        drop(second);
        drop(value);
        assert_eq!(drops.get(), 2);
    }
}

#[test]
fn owned_edit_needs_no_empty_variant_and_preserves_equal_place_leases() {
    let drops = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let layout = DynamicLayout::variant(Type::named("NonEmpty"), vec![item.clone()]).unwrap();
    let mut value = DynamicValue::variant(
        layout.clone(),
        0,
        DynamicValue::from_rust(item, Probe(drops.clone())).unwrap(),
    )
    .unwrap();
    let first = value.reference_path(&[]).unwrap();
    let second = value.reference_path(&[]).unwrap();
    value
        .view_mut()
        .with_edit(|edited| {
            let (index, item) = edited.take_active_payload().unwrap().unwrap();
            assert!(edited.view().variant_index().is_err());
            *edited = DynamicValue::variant(layout, index, item).unwrap();
        })
        .unwrap();
    assert_eq!(value.variant_index(), Ok(0));
    assert!(value.has_path_references());
    assert_eq!(drops.get(), 0);
    drop(first);
    drop(second);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn owned_edit_rejects_descendant_leases_and_partial_moves_before_calling() {
    let drops = Rc::new(Cell::new(0));
    let (mut value, _, path) = nested(&drops);
    let mut child = path.clone();
    child.push(Step::Index(0));
    let lease = value.reference_path(&child).unwrap();
    assert!(
        value
            .view_path_mut(&path)
            .unwrap()
            .with_edit(|_| panic!("referenced edit must not run"))
            .is_err()
    );
    assert_eq!(value.view_path(&path).unwrap().sequence_len(), Ok(1));
    drop(lease);
    let items = value.take_field(0).unwrap();
    assert!(
        value
            .view_mut()
            .with_edit(|_| panic!("partially moved edit must not run"))
            .is_err()
    );
    assert_eq!(drops.get(), 0);
    drop(value);
    drop(items);
    assert_eq!(drops.get(), 1);
}

#[test]
fn owned_edit_blocks_reentrant_owner_access_until_restoration() {
    let layout = DynamicLayout::copy_of::<i32>(Type::I32);
    let object = rils_value::DynamicObject::<()>::new_shared(
        Rc::new(rils_value::DynamicType::new(layout.clone())),
        DynamicValue::from_rust(layout, 7).unwrap(),
    )
    .unwrap();
    object
        .with_mut(|value| {
            value.view_mut().with_edit(|edited| {
                assert!(
                    object
                        .with(|value| value.view().with_rust::<i32, _>(|v| *v))
                        .is_err()
                );
                assert!(object.with_mut(|_| ()).is_err());
                edited.with_mut::<i32, _>(|value| *value += 1).unwrap();
            })
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        object.with(|value| value.with::<i32, _>(|v| *v)).unwrap(),
        Ok(8)
    );
}

#[test]
fn owned_edit_rejects_incompatible_recovery_without_copying_wrong_bytes() {
    for unwind in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let (mut value, _, mut path) = nested(&drops);
        path.push(Step::Index(0));
        let result = catch_unwind(AssertUnwindSafe(|| {
            value.view_path_mut(&path).unwrap().with_edit(|edited| {
                *edited = DynamicValue::from_rust(DynamicLayout::copy_of::<bool>(Type::Bool), true)
                    .unwrap();
                if unwind {
                    panic!("invalid converter unwound");
                }
            })
        }));
        if unwind {
            assert!(result.is_err());
        } else {
            assert!(result.unwrap().unwrap_err().contains("different layout"));
        }
        assert!(value.view_path(&path).is_err());
        assert_eq!(drops.get(), 1);
        drop(value);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn owned_edit_rejects_moved_or_newly_referenced_recovery() {
    for moved in [false, true] {
        let drops = Rc::new(Cell::new(0));
        let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
        let layout = DynamicLayout::variant(Type::named("NonEmpty"), vec![item.clone()]).unwrap();
        let mut value = DynamicValue::variant(
            layout,
            0,
            DynamicValue::from_rust(item, Probe(drops.clone())).unwrap(),
        )
        .unwrap();
        let error = value.view_mut().with_edit(|edited| {
            if moved {
                drop(edited.take_active_payload().unwrap());
                None
            } else {
                Some(edited.reference_path(&[]).unwrap())
            }
        });
        assert!(error.is_err());
        assert!(value.view().variant_index().is_err());
        assert_eq!(drops.get(), 1);
        drop(value);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn owned_edit_can_transfer_a_checked_receiver_without_a_language_placeholder() {
    let drops = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<Probe>(Type::named("Probe"));
    let mut value = DynamicValue::from_rust(item.clone(), Probe(drops.clone())).unwrap();
    value
        .view_mut()
        .with_edit(|edited| {
            let native = edited
                .take_owned()
                .unwrap()
                .into_rust::<Probe>()
                .ok()
                .unwrap();
            assert_eq!(edited.descriptor().rils_type(), &Type::named("Probe"));
            assert!(edited.with::<Probe, _>(|_| ()).is_err());
            assert!(edited.take_owned().is_err());
            *edited = DynamicValue::from_rust(item, native).unwrap();
        })
        .unwrap();
    assert_eq!(drops.get(), 0);
    assert!(value.with::<Probe, _>(|_| ()).is_ok());
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn owned_transfer_rejects_partial_values_and_live_lexical_references() {
    let drops = Rc::new(Cell::new(0));
    let (mut value, _, path) = nested(&drops);
    let lease = value.reference_path(&path).unwrap();
    assert!(value.take_owned().err().unwrap().contains("referenced"));
    assert_eq!(value.view_path(&path).unwrap().sequence_len(), Ok(1));
    drop(lease);
    let moved = value.take_field(0).unwrap();
    assert!(
        value
            .take_owned()
            .err()
            .unwrap()
            .contains("partially moved")
    );
    assert_eq!(drops.get(), 0);
    drop(moved);
    drop(value);
    assert_eq!(drops.get(), 1);
}
