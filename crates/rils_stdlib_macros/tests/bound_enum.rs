use std::{cell::Cell, rc::Rc};

use rils_stdlib::native::bridge::{BoundBorrow, BoundContext, BoundNative, BoundPlan, BoundPlans};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};

#[path = "fixtures/bound_enum.rs"]
mod fixture;
use fixture::Envelope;

#[derive(Default)]
struct Context(BoundPlans);

impl BoundContext for Context {
    fn plan<T: BoundNative>(&self, layout: Rc<DynamicLayout>) -> Result<Rc<BoundPlan<T>>, String> {
        self.0.plan(layout, self)
    }
}

fn layout(item: Rc<DynamicLayout>, error: Rc<DynamicLayout>) -> Rc<DynamicLayout> {
    let ty = Type::Named {
        name: "Envelope".into(),
        arguments: vec![item.rils_type().clone(), error.rils_type().clone()],
    };
    let pair = DynamicLayout::record(
        Type::named("Envelope::Pair"),
        vec![("0".into(), item), ("1".into(), error.clone())],
    )
    .unwrap();
    let label = DynamicLayout::record(
        Type::named("Envelope::Label"),
        vec![
            ("error".into(), error),
            ("code".into(), DynamicLayout::copy_of::<i32>(Type::I32)),
        ],
    )
    .unwrap();
    DynamicLayout::named_variant(
        ty,
        vec![
            ("Empty".into(), DynamicLayout::copy_of::<()>(Type::Unit)),
            ("Pair".into(), pair),
            ("Label".into(), label),
        ],
    )
    .unwrap()
}

#[test]
fn enum_bound_plans_keep_concrete_types_and_real_shared_fields() {
    let context = Context::default();
    let integer = DynamicLayout::copy_of::<i32>(Type::I32);
    let boolean = DynamicLayout::copy_of::<bool>(Type::Bool);
    let integer_layout = layout(integer.clone(), integer.clone());
    let bool_layout = layout(boolean, integer.clone());
    let first = context
        .plan::<Envelope<DynamicValue, DynamicValue>>(integer_layout.clone())
        .unwrap();
    let repeated = context
        .plan::<Envelope<DynamicValue, DynamicValue>>(integer_layout)
        .unwrap();
    let second = context
        .plan::<Envelope<DynamicValue, DynamicValue>>(bool_layout)
        .unwrap();
    assert!(Rc::ptr_eq(&first, &repeated));
    assert!(!Rc::ptr_eq(&first, &second));
    let empty = second.encode(Envelope::Empty).unwrap();
    assert!(
        <Envelope<DynamicValue, DynamicValue> as BoundBorrow>::borrow(&second, empty.view())
            .unwrap()
            .is_empty()
    );
    let label = first
        .encode(Envelope::Label {
            error: DynamicValue::from_rust(integer, 7_i32).unwrap(),
            code: 42,
        })
        .unwrap();
    let borrowed =
        <Envelope<DynamicValue, DynamicValue> as BoundBorrow>::borrow(&first, label.view())
            .unwrap();
    assert_eq!(borrowed.code(), 42);
    assert!(!borrowed.is_empty());
    assert!(second.decode(label).is_err());
}

struct Tracked(Rc<Cell<usize>>);
impl Drop for Tracked {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn owned_only_enum_does_not_require_roundtrip_or_borrow_capabilities() {
    let context = Context::default();
    let layout = DynamicLayout::named_variant(
        Type::named("OwnedOnly"),
        vec![("Value".into(), DynamicLayout::copy_of::<i32>(Type::I32))],
    )
    .unwrap();
    let plan = context.plan::<fixture::OwnedOnly>(layout).unwrap();
    let value = plan
        .encode(fixture::OwnedOnly::Value(fixture::OwnedLeaf(17)))
        .unwrap();
    assert_eq!(plan.decode(value).unwrap().into_number(), 17);
}

#[test]
fn generic_enum_moves_noncopy_fields_once_and_restores_failed_mutations() {
    let context = Context::default();
    let drops = Rc::new(Cell::new(0));
    let item = DynamicLayout::of::<Tracked>(Type::named("Tracked"));
    let plan = context
        .plan::<Envelope<DynamicValue, DynamicValue>>(layout(item.clone(), item.clone()))
        .unwrap();
    let payload = || DynamicValue::from_rust(item.clone(), Tracked(drops.clone())).unwrap();
    let mut value = plan.encode(Envelope::Pair(payload(), payload())).unwrap();
    let old = plan
        .edit(&mut value, |receiver| receiver.replace(Envelope::Empty))
        .unwrap();
    assert_eq!(drops.get(), 0);
    assert!(plan.decode(value).unwrap().is_empty());
    drop(old);
    assert_eq!(drops.get(), 2);
    let mut value = plan.encode(Envelope::Pair(payload(), payload())).unwrap();
    let result = plan
        .edit(&mut value, |receiver| receiver.__rils_try_clear_then_fail())
        .unwrap();
    assert_eq!(result, Err("cleared".into()));
    assert_eq!(drops.get(), 4);
    assert!(plan.decode(value).unwrap().is_empty());
    let mapped: Result<Envelope<i32, String>, i32> =
        Envelope::<i32, String>::Empty.__rils_try_map(|_| Err(7));
    assert!(matches!(mapped, Ok(Envelope::Empty)));
    assert!(matches!(
        Envelope::<i32, String>::Pair(4, "error".into()).map(|value| value * 2),
        Envelope::Pair(8, _)
    ));
    let mut value = plan.encode(Envelope::Pair(payload(), payload())).unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = plan.edit(&mut value, |receiver| receiver.clear_then_fail());
    }));
    assert!(panic.is_err());
    assert_eq!(drops.get(), 6);
    assert!(plan.decode(value).unwrap().is_empty());
}
