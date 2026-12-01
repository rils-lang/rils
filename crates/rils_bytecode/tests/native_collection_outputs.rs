use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use rils_bytecode::{BytecodeModule, compile};
use rils_execution::{
    Type, Value,
    environment::StorageSlot,
    runtime_builtins::{
        NativeOwnedContext, call_native_context_owned_symbol, call_native_owned_symbol,
        call_native_symbol, publish_native, read_native,
    },
    value::{ReferenceValue, dynamic_option, native_instance::NativeInstancePlace},
};

fn symbol(owner: &str, method: &str) -> &'static str {
    rils_builtins::builtin_member(owner, method)
        .unwrap()
        .native_symbol
        .unwrap()
}

#[test]
fn cloned_map_iterator_releases_partial_output_and_iteration_lease_on_failure() {
    struct Probe(Rc<Cell<usize>>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    let drops = Rc::new(Cell::new(0));
    let key = rils_value::DynamicLayout::copy_of::<i32>(Type::I32);
    let item = rils_value::DynamicLayout::of::<Probe>(Type::named("Probe"));
    let entry = rils_value::DynamicLayout::aggregate(
        Type::Tuple(vec![Type::I32, Type::named("Probe")]),
        vec![("0".into(), key.clone()), ("1".into(), item.clone())],
    )
    .unwrap();
    let map = rils_value::DynamicLayout::sequence::<rils_stdlib::storage::Contiguous>(
        Type::Named {
            name: "HashMap".into(),
            arguments: vec![Type::I32, Type::named("Probe")],
        },
        entry.clone(),
    );
    let entries = (0..2)
        .map(|index| {
            rils_value::DynamicValue::record(
                entry.clone(),
                vec![
                    rils_value::DynamicValue::from_rust(key.clone(), index).unwrap(),
                    rils_value::DynamicValue::from_rust(item.clone(), Probe(drops.clone()))
                        .unwrap(),
                ],
            )
            .unwrap()
        })
        .collect();
    let owner =
        borrow(publish_native(rils_value::DynamicValue::sequence(map, entries).unwrap()).unwrap());
    let mut callbacks = 0;
    let result = call_native_context_owned_symbol(
        symbol("HashMap", "values_cloned"),
        vec![owner.clone()],
        &NativeOwnedContext::default(),
        &mut |_, _, _, _| -> Result<Option<Value>, String> {
            callbacks += 1;
            let error =
                call_native_symbol(symbol("HashMap", "clear"), std::slice::from_ref(&owner))
                    .unwrap()
                    .unwrap_err();
            assert!(
                error.contains("iterat") || error.contains("referenced"),
                "{error}"
            );
            if callbacks == 2 {
                return Err("clone failed".into());
            }
            publish_native(rils_value::DynamicValue::from_rust(
                item.clone(),
                Probe(drops.clone()),
            )?)
            .map(Some)
        },
    )
    .unwrap();
    assert!(result.is_err());
    assert_eq!(callbacks, 2);
    assert_eq!(
        drops.get(),
        1,
        "the successfully cloned partial result must be dropped"
    );
    call_native_symbol(symbol("HashMap", "clear"), &[owner])
        .unwrap()
        .unwrap();
    assert_eq!(
        drops.get(),
        3,
        "the source lease must be released after the error"
    );
}

fn borrow(value: Value) -> Value {
    let slot = Rc::new(RefCell::new(StorageSlot::uninitialized(true)));
    slot.borrow_mut().initialize(value);
    Value::from_reference(Rc::new(ReferenceValue::new_storage(slot, true)))
}

fn call_with_clone(symbol: &str, arguments: Vec<Value>) -> Value {
    call_native_context_owned_symbol(
        symbol,
        arguments,
        &NativeOwnedContext::default(),
        &mut |receiver, trait_type, method, _| -> Result<Option<Value>, String> {
            if trait_type.to_string().ends_with("Clone") && method == "clone" {
                let value = read_native(receiver, |read| {
                    let rils_native::NativeRead::View(view) = read else {
                        return Err("clone callback expects native record".into());
                    };
                    let layout = view.layout()?;
                    let field = view.field(0)?;
                    let text =
                        field.with_rust::<rils_stdlib::stdlib::string::String, _>(Clone::clone)?;
                    let text = rils_value::DynamicValue::from_rust(field.layout()?, text)?;
                    rils_value::DynamicValue::record(layout, vec![text])
                })?;
                return publish_native(value).map(Some);
            }
            Ok(None)
        },
    )
    .unwrap()
    .unwrap()
}

#[track_caller]
fn assert_item(option: Value) {
    let item = dynamic_option::take_owned_with_definitions(option, &[], &[])
        .unwrap()
        .unwrap();
    let definition = rils_execution::value::native_instance::value_definition(&item)
        .unwrap()
        .expect("output must retain Item without the original execution context");
    assert!(
        matches!(definition, rils_execution::declaration::Declaration::StructType(definition) if definition.name == "Item")
    );
}

#[test]
fn collection_outputs_retain_declarations_after_leaving_the_execution_context() {
    let source = include_str!("fixtures/native_collection_outputs.rils");
    let module = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    for value in [
        rils_runtime::eval_value(source).unwrap(),
        module.execute_value().unwrap(),
        loaded.execute_value().unwrap(),
    ] {
        let Value::Dynamic(tuple) = value else {
            panic!("native tuple expected")
        };
        for (index, owner) in [(0, "HashMap"), (1, "BTreeMap")] {
            let map = NativeInstancePlace::new(tuple.clone())
                .unwrap()
                .field(&index.to_string())
                .unwrap()
                .take()
                .unwrap();
            let receiver = borrow(map);
            let key = borrow(Value::from(rils_execution::value::native_i32(1)));
            assert_item(call_with_clone(
                symbol(owner, "get_cloned"),
                vec![receiver.clone(), key.clone()],
            ));
            if owner == "HashMap" {
                let iterator =
                    call_with_clone(symbol(owner, "values_cloned"), vec![receiver.clone()]);
                let Value::Native(iterator) = iterator else {
                    panic!("owned iterator expected")
                };
                assert_item(
                    iterator
                        .call(rils_execution::value::native_ops::NEXT, &[])
                        .unwrap()
                        .unwrap(),
                );
                assert!(
                    iterator
                        .call(rils_execution::value::native_ops::NEXT, &[])
                        .unwrap()
                        .unwrap()
                        .with_native_view(|view| view.option_is_some())
                        .unwrap()
                        .is_ok_and(|present| !present)
                );
            }
            let borrowed =
                call_native_symbol(symbol(owner, "iter"), std::slice::from_ref(&receiver))
                    .unwrap()
                    .unwrap();
            let Value::Native(borrowed) = borrowed else {
                panic!("native borrowed iterator expected")
            };
            {
                let Value::Dynamic(pair) = rils_execution::value::native_ops::next(&borrowed)
                    .unwrap()
                    .unwrap()
                    .unwrap()
                else {
                    panic!("native reference pair expected")
                };
                let item = NativeInstancePlace::new(pair)
                    .unwrap()
                    .field("1")
                    .unwrap()
                    .take()
                    .unwrap();
                assert!(matches!(
                    rils_execution::value::native_instance::value_definition(&item).unwrap(),
                    Some(rils_execution::declaration::Declaration::StructType(definition)) if definition.name == "Item"
                ));
            }
            drop(borrowed);
            assert_item(
                call_native_symbol(symbol(owner, "remove"), &[receiver, key])
                    .unwrap()
                    .unwrap(),
            );
        }
        let set = NativeInstancePlace::new(tuple)
            .unwrap()
            .field("2")
            .unwrap()
            .take()
            .unwrap();
        let receiver = borrow(set.clone());
        let error = call_native_symbol(
            symbol("HashSet", "union"),
            &[receiver.clone(), receiver.clone()],
        )
        .unwrap()
        .unwrap_err();
        assert!(error.contains("hash"), "{error}");
        drop(receiver);
        let iterator = call_native_owned_symbol(
            symbol("HashSet", "into_iter"),
            vec![set],
            &NativeOwnedContext::default(),
        )
        .unwrap()
        .unwrap();
        let Value::Native(iterator) = iterator else {
            panic!("owned set iterator expected")
        };
        assert_item(
            iterator
                .call(rils_execution::value::native_ops::NEXT, &[])
                .unwrap()
                .unwrap(),
        );
    }
}
