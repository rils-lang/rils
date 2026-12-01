use super::{Call, NativeRecordCodec, Rc, Type, signature::Signature};
use crate::{
    Value,
    runtime_builtins::{NativeOwnedContext, call_native_owned_symbol},
    value::{NativeType, dynamic_option, storage::TypedStorageContext},
};

#[test]
fn empty_scalar_results_discard_input_registration_before_any_child_conversion() {
    for depth in [1, 2] {
        let descriptor = Rc::new(
            NativeType::new::<usize>(Type::USIZE)
                .with_copy::<usize>()
                .register_method("child_only", |_| Ok(crate::value::native_unit().into())),
        );
        let mut codec = NativeRecordCodec::new().with_owned_conversion();
        codec.register_native_type(descriptor).unwrap();
        let mut result_type = Type::USIZE;
        for _ in 0..depth {
            result_type = Type::Option(Box::new(result_type));
        }
        let mut call = Call {
            signature: Signature {
                owner: Type::Named {
                    name: "Rc".into(),
                    arguments: vec![Type::USIZE],
                },
                parameters: Vec::new(),
                result: result_type.clone(),
            },
            parameters: Vec::new(),
            codec,
            hosts: Vec::new(),
            receiver: None,
        };
        call.fresh_result_context();
        let result = call.option(&result_type, None).unwrap();
        let result = call.finish(result).unwrap();

        let mut fallback = Value::from(crate::value::native_usize(3));
        let storage = TypedStorageContext::new(&[], &[]);
        for _ in 1..depth {
            fallback = storage
                .construct_option(
                    &Type::Option(Box::new(Type::of_value(&fallback).unwrap())),
                    Some(fallback),
                )
                .unwrap();
        }
        let mut value = call_native_owned_symbol(
            rils_builtins::builtin("Option")
                .unwrap()
                .member("unwrap_or")
                .unwrap()
                .native_symbol
                .unwrap(),
            vec![result, fallback],
            &NativeOwnedContext::default(),
        )
        .unwrap()
        .unwrap();
        for _ in 1..depth {
            value = dynamic_option::take_owned(value).unwrap().unwrap();
        }
        assert_eq!(value.get_cloned::<usize>().unwrap(), 3);
        let Value::Native(value) = value else {
            panic!("standard scalar output");
        };
        assert!(value.call("child_only", &[]).is_none());
    }
}
