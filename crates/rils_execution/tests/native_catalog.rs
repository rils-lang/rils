use rils_execution::runtime_builtins::{
    NativeCallError, NativeOwnedContext, call_native_owned_symbol, call_native_symbol,
    call_native_symbol_with_callback, requires_owned_native_call,
};

#[test]
fn internal_context_entry_resolves_the_language_function_symbol() {
    let declaration = rils_builtins::builtin_function("clone").unwrap();
    let symbol = declaration.native_symbol.unwrap();
    assert_eq!(
        rils_builtins::native_function(symbol).unwrap().path,
        "clone"
    );
    assert!(rils_builtins::builtin(symbol).is_none());
    assert!(call_native_symbol(symbol, &[]).unwrap().is_err());
    let result = call_native_symbol(symbol, &[rils_execution::value::native_i32(42).into()])
        .expect("the declared internal context entry must have a native bridge")
        .unwrap();
    assert_eq!(result.get_cloned::<i32>(), Ok(42));
}

#[test]
fn every_native_member_has_a_bridge_and_rejects_missing_arguments() {
    for declaration in rils_builtins::BUILTINS {
        for member in declaration.members {
            let Some(symbol) = member.native_symbol else {
                continue;
            };
            let zero_arguments = member.signature.is_some_and(|signature| {
                signature.parameters.is_empty() && member.receiver.is_none()
            });
            let result = if requires_owned_native_call(symbol) {
                call_native_owned_symbol(
                    symbol,
                    Vec::new(),
                    &NativeOwnedContext {
                        structs: Vec::new(),
                        enums: Vec::new(),
                        ..Default::default()
                    },
                )
            } else {
                call_native_symbol(symbol, &[])
            }
            .unwrap_or_else(|| panic!("missing generated native bridge for {symbol}"));
            if !zero_arguments {
                assert!(result.is_err(), "{symbol} accepted a missing receiver");
            }
        }
    }
}

#[test]
fn every_declared_callback_has_a_generated_entry_point() {
    let symbols = rils_builtins::BUILTINS
        .iter()
        .flat_map(|declaration| {
            declaration.native_symbol.into_iter().chain(
                declaration
                    .members
                    .iter()
                    .filter_map(|member| member.native_symbol),
            )
        })
        .filter(|symbol| rils_builtins::requires_native_callback(symbol));
    let mut checked = 0;
    for symbol in symbols {
        checked += 1;
        let result = call_native_symbol_with_callback(
            symbol,
            vec![],
            &NativeOwnedContext::default(),
            None,
            &mut |_, _| -> Result<rils_execution::Value, ()> {
                panic!("invalid arity invoked callback for {symbol}")
            },
        )
        .unwrap_or_else(|| panic!("missing generated callback bridge for {symbol}"));
        assert!(
            matches!(result, Err(NativeCallError::Bridge(_))),
            "{symbol} accepted missing arguments"
        );
    }
    assert!(checked > 0);
}

#[test]
fn iterator_trait_symbol_advances_the_original_native_receiver() {
    use rils_execution::{
        Type, Value,
        environment::StorageSlot,
        value::{
            OwnedIteratorValue, ReferenceValue, dynamic_option, record_codec::NativeRecordCodec,
        },
    };
    use std::{cell::RefCell, rc::Rc};

    let member = rils_builtins::builtin_member("Iterator", "next").unwrap();
    assert!(
        member.trait_name.is_none(),
        "the trait declaration is its own owner"
    );
    let symbol = member.native_symbol.unwrap();
    let layout = NativeOwnedContext::default().layout(&Type::I32).unwrap();
    let iterator = Value::from_owned_iterator(
        OwnedIteratorValue::from_native(
            vec![rils_value::DynamicValue::from_rust(layout.clone(), 42i32).unwrap()],
            layout,
            NativeRecordCodec::new(),
        )
        .unwrap(),
    );
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    slot.borrow_mut().initialize(iterator);
    let receiver = Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)));
    let first = call_native_symbol(symbol, std::slice::from_ref(&receiver))
        .unwrap()
        .unwrap();
    assert_eq!(
        dynamic_option::take_owned(first)
            .unwrap()
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
    let exhausted = call_native_symbol(symbol, &[receiver]).unwrap().unwrap();
    assert_eq!(
        Type::of_value(&exhausted),
        Some(Type::Option(Box::new(Type::I32)))
    );
    assert!(dynamic_option::take_owned(exhausted).unwrap().is_none());
}
