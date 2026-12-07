use rils_native::OpaqueNative;
use rils_stdlib::stdlib::{basic::Box as NativeBox, option::Option, rc};
use rils_syntax::Type;
use rils_value::{DynamicLayout, DynamicValue};
use std::{cell::Cell, rc::Rc};

type NativeRc = rc::Rc<DynamicValue>;
type NativeWeak = rc::Weak<DynamicValue>;

struct Probe {
    text: String,
    drops: Rc<Cell<usize>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn handle_type<T: OpaqueNative>() -> Type {
    Type::Named {
        name: T::NAME.into(),
        arguments: vec![Type::named("Probe")],
    }
}

fn native<T: OpaqueNative>(value: T) -> DynamicValue {
    DynamicValue::from_rust(T::layout(&handle_type::<T>()).unwrap(), value).unwrap()
}

fn probe(drops: &Rc<Cell<usize>>) -> (DynamicValue, *const u8) {
    let text = "owned child".to_owned();
    let address = text.as_ptr();
    (
        DynamicValue::from_rust(
            DynamicLayout::of::<Probe>(Type::named("Probe")),
            Probe {
                text,
                drops: drops.clone(),
            },
        )
        .unwrap(),
        address,
    )
}

#[test]
fn native_handles_execute_declared_bodies_and_clone_without_cloning_the_child() {
    let drops = Rc::new(Cell::new(0));
    let (value, address) = probe(&drops);
    let owner = native(NativeRc::new(value));
    let observer = native(owner.with::<NativeRc, _>(NativeRc::downgrade).unwrap());
    for _ in 0..3 {
        assert_eq!(owner.with::<NativeRc, _>(NativeRc::strong_count), Ok(1));
        assert_eq!(
            observer.with::<NativeWeak, _>(NativeWeak::strong_count),
            Ok(1)
        );
        assert_eq!(
            observer.with::<NativeWeak, _>(NativeWeak::weak_count),
            Ok(1)
        );
    }

    let registry = rils_stdlib::native::registry();
    let copy = registry.clone_borrowed_element(&owner).unwrap();
    assert_eq!(owner.with::<NativeRc, _>(NativeRc::strong_count), Ok(2));
    assert_eq!(
        copy.with::<NativeRc, _>(|handle| {
            handle
                .as_ref()
                .with::<Probe, _>(|value| value.text.as_ptr())
        }),
        Ok(Ok(address))
    );
    let weak_copy = registry.clone_borrowed_element(&observer).unwrap();
    assert_eq!(
        observer.with::<NativeWeak, _>(NativeWeak::weak_count),
        Ok(2)
    );
    drop(weak_copy);
    assert_eq!(
        observer.with::<NativeWeak, _>(NativeWeak::weak_count),
        Ok(1)
    );

    let Option::Some(upgraded) = observer.with::<NativeWeak, _>(NativeWeak::upgrade).unwrap()
    else {
        panic!("the allocation still has strong owners");
    };
    assert_eq!(upgraded.strong_count(), 3);
    assert_eq!(drops.get(), 0);
    drop(copy);
    drop(owner);
    assert_eq!(upgraded.strong_count(), 1);
    assert_eq!(drops.get(), 0);
    drop(upgraded);
    assert_eq!(drops.get(), 1);
    assert_eq!(
        observer.with::<NativeWeak, _>(NativeWeak::strong_count),
        Ok(0)
    );
    assert!(matches!(
        observer.with::<NativeWeak, _>(NativeWeak::upgrade).unwrap(),
        Option::None
    ));
    drop(observer);
    assert_eq!(drops.get(), 1);
}

#[test]
fn opaque_box_uses_the_declared_owned_body_and_does_not_gain_clone() {
    let drops = Rc::new(Cell::new(0));
    let (value, address) = probe(&drops);
    let boxed = native(NativeBox::<DynamicValue, rils_value::DynamicSlot>::new(value).unwrap());
    assert!(
        rils_stdlib::native::registry()
            .clone_borrowed_element(&boxed)
            .is_err()
    );
    let value = boxed
        .into_rust::<NativeBox<DynamicValue, rils_value::DynamicSlot>>()
        .map_err(|failure| failure.1)
        .unwrap()
        .into_inner()
        .unwrap();
    assert_eq!(
        value.with::<Probe, _>(|value| value.text.as_ptr()),
        Ok(address)
    );
    assert_eq!(drops.get(), 0);
    drop(value);
    assert_eq!(drops.get(), 1);
}

#[test]
fn opaque_clone_rejects_other_handle_payloads() {
    let drops = Rc::new(Cell::new(0));
    let (value, _) = probe(&drops);
    let owner = native(NativeRc::new(value));
    let observer = native(owner.with::<NativeRc, _>(NativeRc::downgrade).unwrap());
    assert!(NativeRc::clone_borrowed(observer.view()).is_err());
    assert!(NativeWeak::clone_borrowed(owner.view()).is_err());
}
