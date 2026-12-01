use super::{LAYOUT_CAPACITY, ReferenceValue, Type};
use crate::value::record_codec::NativeRecordCodec;
use std::rc::Rc;

#[test]
fn reference_layouts_preserve_the_full_type_and_live_handles_survive_eviction() {
    let item = |argument| Type::Named {
        name: "Item".into(),
        arguments: vec![argument],
    };
    let referent = item(Type::I32);
    let layout = ReferenceValue::handle_layout(false, &referent);
    let codec = NativeRecordCodec::new();
    let resolved = codec.resolve_layout(layout.rils_type(), &[]).unwrap();
    assert!(Rc::ptr_eq(&layout, &resolved));
    for other in [
        ReferenceValue::handle_layout(true, &referent),
        ReferenceValue::handle_layout(false, &item(Type::String)),
        ReferenceValue::handle_layout(false, layout.rils_type()),
    ] {
        assert!(!layout.compatible_with(&other));
    }

    let evicted = Rc::downgrade(&ReferenceValue::handle_layout(true, &Type::Bool));
    for length in 0..LAYOUT_CAPACITY {
        ReferenceValue::handle_layout(
            false,
            &Type::Array {
                element: Box::new(Type::I32),
                length,
            },
        );
    }
    assert!(evicted.upgrade().is_none());
    let rebuilt = ReferenceValue::handle_layout(false, &referent);
    assert!(!Rc::ptr_eq(&layout, &rebuilt));
    assert!(layout.compatible_with(&rebuilt));
}
