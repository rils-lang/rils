use super::*;
use crate::runtime_builtins::MemberSite;
use crate::{
    environment::StorageSlot,
    value::{ReferenceValue, native_bool, native_string},
};
use rils_stdlib::stdlib::{
    option::Option as NativeOption, result::Result as NativeResult, string::String as NativeString,
};
use rils_value::DynamicValue;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn symbol(method: &str) -> &'static str {
    rils_builtins::builtin_member("Option", method)
        .unwrap()
        .native_symbol
        .unwrap()
}

fn receiver(context: &NativeOwnedContext) -> Value {
    let value = context
        .storage()
        .construct_option(
            &Type::Option(Box::new(Type::String)),
            Some(Value::from(native_string("before"))),
        )
        .unwrap();
    let storage = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    storage.borrow_mut().initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, true)))
}

fn assert_receiver(receiver: &Value, expected: Option<&str>) {
    let actual = receiver
        .as_reference()
        .unwrap()
        .with_native_view(|view| {
            assert_eq!(
                view.layout().unwrap().rils_type(),
                &Type::Option(Box::new(Type::String))
            );
            if view.option_is_some()? {
                view.option_item()?
                    .with_rust::<NativeString, _>(|text| text.as_ref().clone())
                    .map(Some)
            } else {
                Ok(None)
            }
        })
        .unwrap()
        .unwrap();
    assert_eq!(actual.as_deref(), expected);
}

struct Replacement {
    call: Call,
    receiver: Value,
    plan: Rc<BoundPlan<NativeOption<Value>>>,
    next: Value,
}

fn replacement() -> Replacement {
    let context = NativeOwnedContext::default();
    let receiver = receiver(&context);
    let mut arguments = vec![receiver.clone(), Value::from(native_string("after"))];
    let call = Call::prepare(
        &MemberSite::new(symbol("replace")),
        &arguments,
        &context,
        None,
    )
    .unwrap();
    let argument = call.plan::<Value>(call.argument_type(0)).unwrap();
    let next = call
        .decode_with(arguments.pop().unwrap(), &argument)
        .unwrap();
    let plan = call
        .plan::<NativeOption<Value>>(call.receiver_type())
        .unwrap();
    Replacement {
        call,
        receiver,
        plan,
        next,
    }
}

#[test]
fn prepare_rejects_invalid_calls_before_changing_a_mutable_receiver() {
    let context = NativeOwnedContext::default();
    let receiver = receiver(&context);
    for (name, arguments, expected) in [
        (
            "argument type",
            vec![receiver.clone(), Value::from(native_bool(true))],
            None,
        ),
        ("arity", vec![receiver.clone()], None),
        (
            "result type",
            vec![receiver.clone(), Value::from(native_string("unused"))],
            Some(Type::Option(Box::new(Type::Bool))),
        ),
    ] {
        assert!(
            Call::prepare(
                &MemberSite::new(symbol("replace")),
                &arguments,
                &context,
                expected.as_ref()
            )
            .is_err(),
            "{name}"
        );
        assert_receiver(&receiver, Some("before"));
    }
}

#[test]
fn mutable_method_errors_preserve_effective_non_copy_receiver_changes() {
    let Replacement {
        call,
        receiver,
        plan,
        next,
    } = replacement();
    let result = call
        .with_mut(&receiver, &plan, |native| {
            drop(native.replace(next));
            Err::<(), _>("native method failed after replacement")
        })
        .unwrap();
    assert_eq!(result, Err("native method failed after replacement"));
    assert_receiver(&receiver, Some("after"));
}

#[test]
fn mutable_method_unwind_restores_its_current_receiver() {
    let Replacement {
        call,
        receiver,
        plan,
        next,
    } = replacement();
    let result = catch_unwind(AssertUnwindSafe(|| {
        call.with_mut::<_, ()>(&receiver, &plan, |native| {
            drop(native.replace(next));
            panic!("native method unwound after replacement");
        })
        .unwrap();
    }));
    assert!(result.is_err());
    assert_receiver(&receiver, Some("after"));
}

#[test]
fn output_validation_fails_after_the_mutable_receiver_has_been_restored() {
    let Replacement {
        call,
        receiver,
        plan,
        next,
    } = replacement();
    let output = call
        .plan::<NativeOption<Value>>(call.result_type())
        .unwrap();
    let result = call
        .with_mut(&receiver, &plan, |native| {
            drop(native.replace(next));
            NativeOption::Some(Value::from(native_bool(true)))
        })
        .unwrap();
    assert_receiver(&receiver, Some("after"));
    let error = call.encode_with(result, &output).err().unwrap();
    assert!(error.contains("different language type"), "{error}");
    assert_receiver(&receiver, Some("after"));
}

#[test]
fn take_restores_an_empty_receiver_before_a_method_error_is_returned() {
    let context = NativeOwnedContext::default();
    let receiver = receiver(&context);
    let call = Call::prepare(
        &MemberSite::new(symbol("take")),
        std::slice::from_ref(&receiver),
        &context,
        None,
    )
    .unwrap();
    let plan = call
        .plan::<NativeOption<Value>>(call.receiver_type())
        .unwrap();
    let result = call
        .with_mut(&receiver, &plan, |native| {
            drop(native.take());
            Err::<(), _>("native method failed after take")
        })
        .unwrap();
    assert_eq!(result, Err("native method failed after take"));
    assert_receiver(&receiver, None);
}

fn native_result(payload: DynamicValue, codec: NativeRecordCodec) -> Value {
    let layout = DynamicLayout::variant(
        Type::Result(
            Box::new(payload.descriptor().rils_type().clone()),
            Box::new(Type::Bool),
        ),
        vec![
            payload.layout_handle(),
            DynamicLayout::copy_of::<bool>(Type::Bool),
        ],
    )
    .unwrap();
    crate::value::native_instance::from_native(
        DynamicValue::variant(layout, 0, payload).unwrap(),
        Rc::new(codec),
    )
    .unwrap()
}

fn result_ok(value: Value) -> Value {
    let symbol = rils_builtins::builtin_member("Result", "ok")
        .unwrap()
        .native_symbol
        .unwrap();
    let call = Call::prepare(
        &MemberSite::new(symbol),
        std::slice::from_ref(&value),
        &NativeOwnedContext::default(),
        None,
    )
    .unwrap();
    let input = call
        .plan::<NativeResult<Value, Value>>(call.receiver_type())
        .unwrap();
    let output = call
        .plan::<NativeOption<Value>>(call.result_type())
        .unwrap();
    let native = call.decode_with(value, &input).unwrap();
    call.encode_with(native.ok(), &output).unwrap()
}

#[test]
fn new_composite_outputs_reuse_registered_and_unregistered_native_children() {
    for registered in [false, true] {
        let ty = Type::named("Payload");
        let descriptor = Rc::new(crate::value::NativeType::new::<String>(ty.clone()));
        let layout = descriptor.layout_handle();
        let mut codec = NativeRecordCodec::new();
        if registered {
            codec.register_native_type(descriptor).unwrap();
        }
        let input = native_result(
            DynamicValue::from_rust(layout.clone(), String::from("original payload")).unwrap(),
            codec,
        );
        let output = result_ok(input);
        borrowed::with_referent(&output, |read| {
            let borrowed::Read::View(view) = read else {
                panic!("expected an optional native aggregate");
            };
            let item = view.option_item().unwrap();
            assert!(item.layout().unwrap().compatible_with(&layout));
            item.with_rust::<String, _>(|text| assert_eq!(text, "original payload"))
                .unwrap();
        })
        .unwrap();
    }
}

#[test]
fn bound_layouts_are_isolated_between_calls_and_conflicts_fail_before_consumption() {
    let ty = Type::named("Payload");
    let payloads = [
        DynamicValue::from_rust(
            DynamicLayout::of::<String>(ty.clone()),
            String::from("first"),
        )
        .unwrap(),
        DynamicValue::from_rust(DynamicLayout::of::<Vec<u8>>(ty), vec![2_u8]).unwrap(),
    ];
    let mut options = Vec::new();
    for payload in payloads {
        let layout = payload.layout_handle();
        let output = result_ok(native_result(payload, NativeRecordCodec::new()));
        borrowed::with_referent(&output, |read| {
            let borrowed::Read::View(view) = read else {
                panic!("expected an optional native aggregate");
            };
            assert!(
                view.option_item()
                    .unwrap()
                    .layout()
                    .unwrap()
                    .compatible_with(&layout)
            );
        })
        .unwrap();
        options.push(output);
    }
    let error = Call::prepare(
        &MemberSite::new(symbol("or")),
        &options,
        &NativeOwnedContext::default(),
        None,
    )
    .err()
    .unwrap();
    assert!(error.contains("conflicting native layouts"), "{error}");
    for option in &options {
        borrowed::with_referent(option, |read| {
            let borrowed::Read::View(view) = read else {
                panic!("expected an optional native aggregate");
            };
            assert!(view.option_is_some().unwrap());
        })
        .unwrap();
    }
}

#[test]
fn unrelated_opaque_bindings_do_not_change_deferred_collection_compatibility() {
    let payload = DynamicValue::from_rust(
        DynamicLayout::of::<String>(Type::named("UnknownPayload")),
        String::from("owned"),
    )
    .unwrap();
    let input = native_result(payload, NativeRecordCodec::new());
    let symbol = rils_builtins::builtin_member("Result", "ok")
        .unwrap()
        .native_symbol
        .unwrap();
    let call = Call::prepare(
        &MemberSite::new(symbol),
        &[input],
        &NativeOwnedContext::default(),
        None,
    )
    .unwrap();
    let vector = Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::I32],
    };
    let bound = call.layout(&vector).unwrap();
    let ordinary = NativeRecordCodec::new()
        .resolve_layout(&vector, &[])
        .unwrap();
    assert!(bound.compatible_with(&ordinary));
    assert!(ordinary.compatible_with(&bound));
}
