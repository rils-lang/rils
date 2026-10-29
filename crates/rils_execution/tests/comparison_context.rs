use rils_execution::{
    Type, Value,
    runtime_builtins::{NativeCallError, compare_script, publish_native},
    value::native_i32,
};
use rils_value::{DynamicLayout, DynamicValue};
use std::cmp::Ordering;

fn ordering(index: usize) -> Value {
    let unit = DynamicLayout::copy_of::<()>(Type::Unit);
    let layout = DynamicLayout::variant(Type::named("Ordering"), vec![unit.clone(); 3]).unwrap();
    let payload = DynamicValue::from_rust(unit, ()).unwrap();
    publish_native(DynamicValue::variant(layout, index, payload).unwrap()).unwrap()
}

#[test]
fn declared_native_comparison_uses_borrowed_values() {
    let left = Value::from(native_i32(4));
    let right = Value::from(native_i32(9));
    let result = compare_script(&left, &right, &mut |_, _, _, _| Ok::<_, String>(None));
    assert_eq!(result.unwrap(), Ordering::Less);
    assert_eq!(left.get_cloned::<i32>(), Ok(4));
    assert_eq!(right.get_cloned::<i32>(), Ok(9));
}

#[test]
fn script_comparison_result_and_callback_error_are_preserved() {
    let left = Value::from(native_i32(4));
    let right = Value::from(native_i32(9));
    for (index, expected) in [
        (0, Ordering::Less),
        (1, Ordering::Equal),
        (2, Ordering::Greater),
    ] {
        let result = compare_script(
            &left,
            &right,
            &mut |receiver, trait_name, method, arguments| {
                assert!(receiver.as_reference().is_some());
                assert!(!receiver.as_reference().unwrap().mutable);
                assert_eq!(
                    (trait_name, method),
                    (&Type::named("core::cmp::Ord"), "cmp")
                );
                assert!(arguments[0].as_reference().is_some());
                assert!(!arguments[0].as_reference().unwrap().mutable);
                Ok::<_, u32>(Some(ordering(index)))
            },
        );
        assert_eq!(result.unwrap(), expected);
    }
    let result = compare_script(&left, &right, &mut |_, _, _, _| Err::<Option<Value>, _>(42));
    assert!(matches!(result, Err(NativeCallError::Callback(42))));
}

#[test]
fn mismatched_types_are_rejected_before_callback_dispatch() {
    let left = Value::from(native_i32(4));
    let right = Value::from(rils_execution::value::native_i64(4));
    let result = compare_script(&left, &right, &mut |_, _, _, _| {
        panic!("incompatible types must not reach trait dispatch");
        #[allow(unreachable_code)]
        Ok::<_, String>(None)
    });
    assert!(matches!(result, Err(NativeCallError::Bridge(_))));
}
