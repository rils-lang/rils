use rils_execution::{
    Type, Value,
    runtime_builtins::{NativeOwnedContext, call_native_owned_symbol},
};

#[test]
fn sum_methods_reject_receivers_from_another_declared_owner() {
    let context = NativeOwnedContext::default();
    for owner in ["Option", "Result"] {
        for matches_owner in [true, false] {
            let option_receiver = (owner == "Option") == matches_owner;
            let item = Value::from(rils_execution::value::native_i32(42));
            let receiver = if option_receiver {
                context
                    .storage()
                    .construct_option(&Type::Option(Box::new(Type::I32)), Some(item))
                    .unwrap()
            } else {
                context
                    .storage()
                    .construct_result(
                        &Type::Result(Box::new(Type::I32), Box::new(Type::String)),
                        Ok(item),
                    )
                    .unwrap()
            };
            let symbol = rils_builtins::builtin_member(owner, "unwrap")
                .unwrap()
                .native_symbol
                .unwrap();
            let result = call_native_owned_symbol(symbol, vec![receiver], &context).unwrap();
            if matches_owner {
                assert_eq!(result.unwrap().get_cloned::<i32>().unwrap(), 42);
            } else {
                let error = result.unwrap_err();
                assert!(error.contains(owner), "{owner}: {error}");
            }
        }
    }
}
