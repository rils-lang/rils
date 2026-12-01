use std::{cell::Cell, rc::Rc};

use rils_stdlib::storage::Contiguous;
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicPathStep as Step, DynamicValue, DynamicValueMut};

struct Probe {
    number: i32,
    drops: Rc<Cell<usize>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn nested(depth: usize, drops: &Rc<Cell<usize>>) -> (DynamicValue, Vec<Step>) {
    let leaf = DynamicLayout::of::<Probe>(Type::named("ProjectionProbe"));
    let mut value = DynamicValue::from_rust(
        leaf.clone(),
        Probe {
            number: 40,
            drops: drops.clone(),
        },
    )
    .unwrap();
    let record =
        DynamicLayout::record(Type::named("LeafHolder"), vec![("value".into(), leaf)]).unwrap();
    value = DynamicValue::record(record, vec![value]).unwrap();
    let mut path = vec![Step::Field(0)];
    for level in 0..depth {
        let child = value.layout_handle();
        let step;
        value = match level % 5 {
            0 => {
                step = Step::Field(0);
                let layout = DynamicLayout::record(
                    Type::named(format!("Layer{level}")),
                    vec![("value".into(), child)],
                )
                .unwrap();
                DynamicValue::record(layout, vec![value]).unwrap()
            }
            1 => {
                step = Step::Some;
                DynamicValue::some(DynamicLayout::option(child).unwrap(), value).unwrap()
            }
            2 => {
                step = Step::Variant(1);
                let layout = DynamicLayout::variant(
                    Type::named(format!("Choice{level}")),
                    vec![DynamicLayout::copy_of::<()>(Type::Unit), child],
                )
                .unwrap();
                DynamicValue::variant(layout, 1, value).unwrap()
            }
            3 => {
                step = Step::Index(0);
                let layout = DynamicLayout::sequence::<Contiguous>(
                    Type::named(format!("Sequence{level}")),
                    child,
                );
                DynamicValue::sequence(layout, vec![value]).unwrap()
            }
            _ => {
                step = Step::Field(0);
                DynamicValue::record(DynamicLayout::array(child, 1).unwrap(), vec![value]).unwrap()
            }
        };
        path.insert(0, step);
    }
    (value, path)
}

fn increment_projected(view: &mut DynamicValueMut<'_>, steps: &[Step]) {
    if let Some((&step, rest)) = steps.split_first() {
        increment_projected(&mut view.project(step).unwrap(), rest);
    } else {
        assert!(view.project(Step::Some).is_err());
        view.with_rust_mut::<Probe, _>(|probe| probe.number += 1)
            .unwrap();
    }
}

#[test]
fn shared_and_mutable_views_preserve_mixed_paths_across_inline_and_heap_depths() {
    for depth in [0, 1, 2, 3, 4, 5, 8, 16] {
        let drops = Rc::new(Cell::new(0));
        let (mut value, path) = nested(depth, &drops);
        let mut view = value.view();
        for step in &path {
            view = view.project(*step).unwrap();
        }
        let cloned = view.clone();
        assert_eq!(cloned.with_rust::<Probe, _>(|p| p.number), Ok(40));
        assert!(cloned.field(0).is_err());
        assert_eq!(
            value
                .view_path(&path)
                .unwrap()
                .with_rust::<Probe, _>(|p| p.number),
            Ok(40)
        );
        assert!(view.copy_owned().is_err());

        increment_projected(&mut value.view_mut(), &path);
        let mut view = value.view_mut();
        for step in &path {
            view = view.into_project(*step).unwrap();
        }
        view.with_rust_mut::<Probe, _>(|p| p.number += 1).unwrap();
        assert_eq!(view.view().with_rust::<Probe, _>(|p| p.number), Ok(42));
        let mut view = value.view_path_mut(&path).unwrap();
        assert!(view.project(Step::Some).is_err());
        assert_eq!(view.view().with_rust::<Probe, _>(|p| p.number), Ok(42));
        assert_eq!(drops.get(), 0);
        drop(value);
        assert_eq!(drops.get(), 1);
    }
}

#[test]
fn spilled_backend_paths_preserve_leases_move_state_and_exactly_once_drop() {
    for depth in [3, 4, 8, 16] {
        let drops = Rc::new(Cell::new(0));
        let (mut value, path) = nested(depth, &drops);
        let first = value.reference_path(&path).unwrap();
        let second = value.reference_path(&path).unwrap();
        assert!(value.take_path_field(&path).is_err());
        let replacement = DynamicValue::from_rust(
            value.view_path(&path).unwrap().layout().unwrap(),
            Probe {
                number: 42,
                drops: drops.clone(),
            },
        )
        .unwrap();
        drop(
            value
                .replace_path_reference(&path, replacement)
                .unwrap()
                .unwrap(),
        );
        assert_eq!(drops.get(), 1);
        drop(first);
        assert!(value.take_path_field(&path).is_err());
        drop(second);
        let moved = value.take_path_field(&path).unwrap();
        assert!(value.view_path(&path).is_err());
        assert!(value.view_path_mut(&path).is_err());
        assert!(value.view().is_partially_moved().unwrap());
        value.put_path_field(&path, moved).unwrap();
        assert!(!value.view().is_partially_moved().unwrap());
        assert_eq!(value.with_path::<Probe, _>(&path, |p| p.number), Ok(42));
        drop(value);
        assert_eq!(drops.get(), 2);
    }
}
