extern crate self as opaque_fixture;

use rils_native::OpaqueNative;
use rils_value::{DynamicLayout, DynamicValue};
use std::{cell::Cell, rc::Rc};

pub use rils_syntax::Type;

type LayoutFn = rils_native::LayoutFactory;

#[path = "fixtures/opaque_storage.rs"]
#[macro_use]
mod fixture;
pub use fixture::{Envelope, PrivateClone, SharedPair, Ticket};

mod envelope_layout {
    use rils_stdlib_macros::decl_rils_layout;
    envelope_definition!(decl_rils_layout);
}
mod shared_pair_layout {
    use rils_stdlib_macros::decl_rils_layout;
    sharedpair_definition!(decl_rils_layout);
}
mod ticket_layout {
    use rils_stdlib_macros::decl_rils_layout;
    ticket_definition!(decl_rils_layout);
}

fn named(name: &str, arguments: Vec<Type>) -> Type {
    Type::Named {
        name: name.into(),
        arguments,
    }
}

struct Tracked(Rc<Cell<usize>>);
impl Drop for Tracked {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn tracked(drops: &Rc<Cell<usize>>) -> DynamicValue {
    DynamicValue::from_rust(
        DynamicLayout::of::<Tracked>(named("Tracked", vec![])),
        Tracked(drops.clone()),
    )
    .unwrap()
}

#[test]
fn opaque_layouts_validate_nominal_arity_without_resolving_indirect_children() {
    for (ty, resolver, expected_parameters) in [
        (
            named("Envelope", vec![named("Node", vec![])]),
            envelope_layout::layout as LayoutFn,
            1,
        ),
        (
            named("SharedPair", vec![Type::I32, Type::Bool]),
            shared_pair_layout::layout as LayoutFn,
            2,
        ),
        (
            named("Ticket", vec![]),
            ticket_layout::layout as LayoutFn,
            0,
        ),
    ] {
        let layout = resolver(&ty, &context()).unwrap().unwrap();
        assert_eq!(layout.rils_type(), &ty);
        assert_eq!(
            match &ty {
                Type::Named { arguments, .. } => arguments.len(),
                _ => unreachable!(),
            },
            expected_parameters
        );
    }
    assert_eq!(<Envelope<DynamicValue> as OpaqueNative>::PARAMETERS, 1);
    assert_eq!(
        <SharedPair<DynamicValue, DynamicValue> as OpaqueNative>::PARAMETERS,
        2
    );
    assert_eq!(<Ticket as OpaqueNative>::PARAMETERS, 0);
    for ty in [
        Type::Bool,
        named("Wrong", vec![Type::I32]),
        named("Envelope", vec![]),
        named("Envelope", vec![Type::I32, Type::Bool]),
    ] {
        assert!(!envelope_layout::matches(&ty));
        assert!(envelope_layout::layout(&ty, &context()).is_none());
    }
    for argument in [Type::Unknown, Type::Variable("T".into())] {
        let ty = named("Envelope", vec![argument]);
        assert!(envelope_layout::layout(&ty, &context()).unwrap().is_err());
    }
}

#[test]
fn declared_clone_shares_nonclone_payloads_and_drops_them_once() {
    type Erased = SharedPair<DynamicValue, DynamicValue>;
    let drops = Rc::new(Cell::new(0));
    let ty = named(
        "SharedPair",
        vec![named("Tracked", vec![]), named("Tracked", vec![])],
    );
    let layout = shared_pair_layout::layout(&ty, &context())
        .unwrap()
        .unwrap();
    assert!(layout.is_rust_type::<Erased>());
    let value = DynamicValue::from_rust(layout, SharedPair::pair(tracked(&drops), tracked(&drops)))
        .unwrap();
    let clone = shared_pair_layout::clone_borrowed(value.view()).unwrap();
    assert_eq!(
        clone.view().with_rust::<Erased, _>(Erased::owners).unwrap(),
        2
    );
    drop(value);
    assert_eq!(drops.get(), 0);
    assert_eq!(
        clone.view().with_rust::<Erased, _>(Erased::owners).unwrap(),
        1
    );
    drop(clone);
    assert_eq!(drops.get(), 2);
}

#[test]
fn unmarked_clone_is_rejected_and_owned_extraction_preserves_payload() {
    let drops = Rc::new(Cell::new(0));
    let ty = named("Envelope", vec![named("Tracked", vec![])]);
    let layout = envelope_layout::layout(&ty, &context()).unwrap().unwrap();
    let value = DynamicValue::from_rust(layout, Envelope::wrap(tracked(&drops))).unwrap();
    assert!(envelope_layout::clone_borrowed(value.view()).is_err());
    let envelope = value
        .into_rust::<Envelope<DynamicValue>>()
        .map_err(|(_, error)| error)
        .unwrap();
    let payload = envelope.extract();
    assert_eq!(drops.get(), 0);
    drop(payload);
    assert_eq!(drops.get(), 1);

    let layout = ticket_layout::layout(&named("Ticket", vec![]), &context())
        .unwrap()
        .unwrap();
    let value = DynamicValue::from_rust(layout, Ticket).unwrap();
    assert!(
        ticket_layout::clone_borrowed(value.view())
            .unwrap()
            .descriptor()
            .is_rust_type::<Ticket>()
    );

    let value = DynamicValue::from_rust(
        PrivateClone::layout(&named("PrivateClone", vec![])).unwrap(),
        PrivateClone.clone(),
    )
    .unwrap();
    assert!(PrivateClone::clone_borrowed(value.view()).is_err());
}

fn context() -> rils_value::LayoutContext {
    struct Source;
    impl rils_value::LayoutSource for Source {
        fn layout(
            &self,
            _: &Type,
            _: &rils_value::LayoutContext,
        ) -> Result<Rc<DynamicLayout>, String> {
            panic!("opaque storage must not resolve indirect children")
        }
    }
    rils_value::LayoutContext::new(Rc::new(Source))
}
