use super::{DeclarationUpdate, NativeRecordCodec, Rc, Type};
use crate::value::{NativeType, native_i32};
use rils_value::DynamicValue;

fn descriptor(name: &str, answer: i32) -> Rc<NativeType> {
    Rc::new(
        NativeType::new::<i32>(Type::named(name))
            .register_method("answer", move |_| Ok(native_i32(answer).into())),
    )
}

fn stage(owner: &NativeRecordCodec, descriptor: &Rc<NativeType>) -> DeclarationUpdate {
    let mut source = NativeRecordCodec::new();
    source.register_native_type(descriptor.clone()).unwrap();
    let payload = DynamicValue::from_rust(descriptor.layout_handle(), 1_i32).unwrap();
    owner
        .prepare_view_declarations(&source, payload.view())
        .unwrap()
        .unwrap()
}

#[test]
fn nested_publication_merges_new_registrations_and_rejects_conflicts_atomically() {
    let owner = NativeRecordCodec::new();
    let snapshot = owner.clone();
    let first = descriptor("First", 1);
    let second = descriptor("Second", 2);
    let first_write = stage(&owner, &first);
    let second_write = stage(&owner, &second);
    let conflicting_write = stage(&owner, &descriptor("First", 3));

    second_write.publish(&owner).unwrap();
    first_write.publish(&owner).unwrap();
    let error = conflicting_write.publish(&owner).unwrap_err();
    assert!(error.contains("conflicting native registration"), "{error}");

    for expected in [&first, &second] {
        let layout = expected.layout_handle();
        let stored = owner.registered_type(&layout).unwrap().unwrap();
        assert!(Rc::ptr_eq(&stored, expected));
        assert!(snapshot.registered_type(&layout).unwrap().is_none());
    }
}
