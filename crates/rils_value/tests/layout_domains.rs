use rils_stdlib::storage::SequenceMutation;
use std::{any::Any, cell::Cell, rc::Rc};

use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue, LayoutContext, LayoutSource};

#[derive(PartialEq)]
struct Declarations {
    growing: bool,
    wide: bool,
}

fn node(item: Type) -> Type {
    Type::Named {
        name: "Node".into(),
        arguments: vec![item],
    }
}

impl LayoutSource for Declarations {
    fn layout(&self, ty: &Type, context: &LayoutContext) -> Result<Rc<DynamicLayout>, String> {
        match ty {
            Type::Named { name, arguments } if name == "Node" => {
                let child = if self.growing {
                    node(Type::Tuple(arguments.clone()))
                } else {
                    ty.clone()
                };
                let children = DynamicLayout::sequence_deferred::<rils_stdlib::storage::Contiguous>(
                    Type::Named {
                        name: "Children".into(),
                        arguments: vec![child.clone()],
                    },
                    context.defer(&child),
                );
                let leaf = if self.wide {
                    DynamicLayout::of::<u64>(Type::named("Leaf"))
                } else {
                    DynamicLayout::of::<Probe>(Type::named("Leaf"))
                };
                DynamicLayout::record(
                    ty.clone(),
                    vec![("leaf".into(), leaf), ("children".into(), children)],
                )
            }
            Type::Bool => Ok(DynamicLayout::copy_of::<bool>(Type::Bool)),
            _ => Err("unknown test declaration".into()),
        }
    }

    fn equivalent(&self, other: &dyn LayoutSource, _: &Type) -> bool {
        (other as &dyn Any).downcast_ref::<Self>() == Some(self)
    }
}

struct Probe(Rc<Cell<usize>>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn context(growing: bool, wide: bool) -> LayoutContext {
    LayoutContext::new(Rc::new(Declarations { growing, wide }))
}

fn children(layout: &DynamicLayout) -> Rc<DynamicLayout> {
    layout.record_fields().unwrap()[1].layout_handle()
}

fn value(
    layout: Rc<DynamicLayout>,
    drops: &Rc<Cell<usize>>,
    items: Vec<DynamicValue>,
) -> DynamicValue {
    let leaf = layout.record_fields().unwrap()[0].layout_handle();
    let items = DynamicValue::sequence(children(&layout), items).unwrap();
    DynamicValue::record(
        layout,
        vec![
            DynamicValue::from_rust(leaf, Probe(drops.clone())).unwrap(),
            items,
        ],
    )
    .unwrap()
}

#[test]
fn recursive_nodes_are_cached_and_extracted_handles_own_the_domain() {
    let context = context(false, false);
    let weak = Rc::downgrade(context.domain());
    let root = context.resolve(&node(Type::I32)).unwrap();
    let count = context.domain().node_count();
    let child = children(&root).sequence_item().unwrap();
    assert_eq!(context.domain().node_count(), count);
    assert!(root.compatible_with(&child));
    drop(root);
    drop(context);
    assert!(weak.upgrade().is_some());
    assert!(
        children(&child)
            .sequence_item()
            .unwrap()
            .compatible_with(&child)
    );
    drop(child);
    assert!(weak.upgrade().is_none());
}

#[test]
fn growing_generic_families_only_materialize_requested_nodes() {
    let left = context(true, false);
    let right = context(true, false);
    let a = left.resolve(&node(Type::I32)).unwrap();
    let b = right.resolve(&node(Type::I32)).unwrap();
    let count = left.domain().node_count();
    assert!(a.compatible_with(&b));
    assert_eq!(left.domain().node_count(), count);
    let child = children(&a).sequence_item().unwrap();
    assert_eq!(child.rils_type(), &node(Type::Tuple(vec![Type::I32])));
    assert!(left.domain().node_count() > count);
    let incompatible = context(true, true).resolve(&node(Type::I32)).unwrap();
    assert!(!children(&a).compatible_with(&children(&incompatible)));
}

#[test]
fn recursive_moves_preserve_exact_noncopy_drops_and_release_all_nodes() {
    let context = context(false, false);
    let weak = Rc::downgrade(context.domain());
    let layout = context.resolve(&node(Type::I32)).unwrap();
    let drops = Rc::new(Cell::new(0));
    let inner = value(layout.clone(), &drops, vec![]);
    let mut outer = value(layout, &drops, vec![inner]);
    let mut children = outer.take_field(1).unwrap();
    let child = children.take_sequence_item(0).unwrap();
    drop(context);
    drop(outer);
    drop(children);
    assert_eq!(drops.get(), 1);
    assert!(weak.upgrade().is_some());
    assert_eq!(child.with_field::<Probe, _>(0, |_| 42).unwrap(), 42);
    drop(child);
    assert_eq!(drops.get(), 2);
    assert!(weak.upgrade().is_none());
}

#[test]
fn failed_nodes_do_not_poison_other_queries() {
    let context = context(false, false);
    let weak = Rc::downgrade(context.domain());
    for _ in 0..2 {
        assert!(context.resolve(&Type::named("Unknown")).is_err());
    }
    assert!(context.resolve(&Type::Bool).unwrap().is_copy());
    drop(context);
    assert!(weak.upgrade().is_none());
}

#[test]
fn cloned_field_and_projected_layout_keep_their_domain_alive() {
    let context = context(false, false);
    let layout = context.resolve(&node(Type::I32)).unwrap();
    let weak = Rc::downgrade(context.domain());
    let field = layout.record_fields().unwrap()[1].clone();
    let drops = Rc::new(Cell::new(0));
    let object = value(layout, &drops, vec![]);
    let projected = object.view().field(1).unwrap().layout().unwrap();
    drop(object);
    drop(context);
    assert!(projected.sequence_item().is_ok());
    drop(projected);
    assert!(field.layout().sequence_item().is_ok());
    drop(field);
    assert!(weak.upgrade().is_none());
    assert_eq!(drops.get(), 1);
}

#[test]
fn interrupted_resolution_leaves_no_partial_node_or_retained_domain() {
    struct Interrupted;
    impl LayoutSource for Interrupted {
        fn layout(&self, ty: &Type, _: &LayoutContext) -> Result<Rc<DynamicLayout>, String> {
            if ty == &Type::Bool {
                Ok(DynamicLayout::copy_of::<bool>(Type::Bool))
            } else {
                panic!("interrupted factory")
            }
        }
    }
    let context = LayoutContext::new(Rc::new(Interrupted));
    let weak = Rc::downgrade(context.domain());
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| context.resolve(&Type::I32)))
            .is_err()
    );
    assert!(
        context
            .resolve(&Type::I32)
            .err()
            .unwrap()
            .contains("interrupted")
    );
    assert!(context.resolve(&Type::Bool).is_ok());
    drop(context);
    assert!(weak.upgrade().is_none());
}

#[test]
fn consuming_cursor_and_yielded_child_outlive_the_recursive_root() {
    let context = context(false, false);
    let weak = Rc::downgrade(context.domain());
    let layout = context.resolve(&node(Type::I32)).unwrap();
    let drops = Rc::new(Cell::new(0));
    let first = value(layout.clone(), &drops, vec![]);
    let second = value(layout.clone(), &drops, vec![]);
    let mut root = value(layout, &drops, vec![first, second]);
    let mut sequence = root.take_field(1).unwrap();
    let mut cursor = sequence.drain_sequence().unwrap();
    drop(root);
    drop(sequence);
    drop(context);
    let child = cursor.next().unwrap().unwrap();
    assert!(children(cursor.item_layout()).sequence_item().is_ok());
    drop(cursor);
    assert_eq!(drops.get(), 2);
    assert_eq!(child.with_field::<Probe, _>(0, |_| 42).unwrap(), 42);
    drop(child);
    assert_eq!(drops.get(), 3);
    assert!(weak.upgrade().is_none());
}
