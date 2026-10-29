use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{
        NativeCallError, call_native_context_symbol, call_native_symbol, publish_native,
    },
    value::ReferenceValue,
};
use rils_stdlib::stdlib::fmt::{FormatterBuffer, context::native_formatter};
use rils_value::{DynamicLayout, DynamicValue};
use std::{cell::RefCell, rc::Rc};

fn symbol(method: &str) -> &'static str {
    rils_builtins::builtin_member("Formatter", method)
        .unwrap()
        .native_symbol
        .unwrap()
}
fn reference(value: Value, mutable: bool) -> Value {
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(mutable)));
    slot.borrow_mut().initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, mutable)))
}

#[test]
fn context_mutation_checks_receiver_and_argument_without_detaching_owner() {
    for mutable in [false, true] {
        let buffer = Rc::new(FormatterBuffer::new(false));
        let receiver = reference(
            publish_native(native_formatter(buffer.clone()).unwrap()).unwrap(),
            mutable,
        );
        let result = call_native_symbol(
            symbol("write_str"),
            &[
                receiver.clone(),
                rils_execution::value::native_string("text").into(),
            ],
        )
        .unwrap();
        assert_eq!(result.is_ok(), mutable);
        assert_eq!(buffer.finish(), if mutable { "text" } else { "" });
        assert!(
            call_native_symbol(
                symbol("write_str"),
                &[receiver, rils_execution::value::native_i32(7).into()]
            )
            .unwrap()
            .is_err()
        );
        assert_eq!(buffer.finish(), if mutable { "text" } else { "" });
    }
}

#[test]
fn context_callbacks_reenter_without_a_rust_borrow_and_preserve_errors() {
    let buffer = Rc::new(FormatterBuffer::new(true));
    let receiver = reference(
        publish_native(native_formatter(buffer.clone()).unwrap()).unwrap(),
        true,
    );
    let leaf = DynamicLayout::copy_of::<i32>(Type::I32);
    let layout =
        DynamicLayout::record(Type::named("Record"), vec![("item".into(), leaf.clone())]).unwrap();
    let record = publish_native(
        DynamicValue::record(layout, vec![DynamicValue::from_rust(leaf, 42i32).unwrap()]).unwrap(),
    )
    .unwrap();
    let mut observed = false;
    let result = call_native_context_symbol(
        symbol("write_derived_debug"),
        &[receiver.clone(), record],
        &mut |value, trait_name, method, arguments| {
            assert!(value.as_reference().is_some());
            assert_eq!((trait_name, method), (&Type::named("Debug"), "fmt"));
            assert_eq!(arguments.len(), 1);
            call_native_symbol(
                symbol("write_str"),
                &[
                    arguments[0].clone(),
                    rils_execution::value::native_string("child").into(),
                ],
            )
            .unwrap()
            .unwrap();
            observed = true;
            Err::<Option<Value>, usize>(73)
        },
    )
    .unwrap();
    assert!(
        matches!(result, Err(NativeCallError::Callback(73))),
        "{result:?}"
    );
    assert!(observed);
    assert_eq!(buffer.depth(), 0);
    assert_eq!(buffer.finish(), "Record {\n    item: child");
    call_native_symbol(
        symbol("write_str"),
        &[
            receiver,
            rils_execution::value::native_string(" recovered").into(),
        ],
    )
    .unwrap()
    .unwrap();
    assert!(buffer.finish().ends_with(" recovered"));
}

#[test]
fn derived_children_preserve_native_methods_and_nested_lexical_references() {
    use rils_execution::value::{
        NativeObject, NativeType, native_instance, record_codec::NativeRecordCodec,
    };

    for borrowed in [false, true] {
        let descriptor = Rc::new(
            NativeType::new::<()>(Type::named("Probe"))
                .register_method("Display::fmt", |_| {
                    Ok(rils_execution::value::native_string("custom").into())
                })
                .register_method("Clone::clone", |_| {
                    panic!("formatting must borrow its children")
                }),
        );
        let mut codec = NativeRecordCodec::new();
        codec.register_native_type(descriptor.clone()).unwrap();
        let native = NativeObject::new(descriptor, ()).unwrap().into();
        let (ty, leaf) = if borrowed {
            let value = reference(reference(native, false), false);
            let ty = Type::of_value(&value).unwrap();
            let layout = DynamicLayout::of::<Rc<ReferenceValue>>(ty.clone());
            let leaf = DynamicValue::from_rust(layout, value.as_reference().unwrap()).unwrap();
            (ty, leaf)
        } else {
            let layout = DynamicLayout::of::<()>(Type::named("Probe"));
            let leaf = codec.into_native(native, layout).unwrap();
            (Type::named("Probe"), leaf)
        };
        let tuple_type = Type::Tuple(vec![ty]);
        let tuple_layout =
            DynamicLayout::aggregate(tuple_type, vec![("0".into(), leaf.layout_handle())]).unwrap();
        let tuple = DynamicValue::record(tuple_layout.clone(), vec![leaf]).unwrap();
        let layout =
            DynamicLayout::record(Type::named("Record"), vec![("item".into(), tuple_layout)])
                .unwrap();
        let record = native_instance::from_native(
            DynamicValue::record(layout, vec![tuple]).unwrap(),
            Rc::new(codec),
        )
        .unwrap();
        let buffer = Rc::new(FormatterBuffer::new(false));
        let receiver = reference(
            publish_native(native_formatter(buffer.clone()).unwrap()).unwrap(),
            true,
        );
        call_native_context_symbol(
            symbol("write_derived_debug"),
            &[receiver, record],
            &mut |_, _, _, _| Ok::<_, String>(None),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            buffer.finish(),
            "Record { item: (custom,) }",
            "borrowed: {borrowed}"
        );
    }
}
