use rils_execution::{
    Type, Value,
    runtime_builtins::{
        NativeOwnedContext, call_native_constructor_symbol, call_native_owned_symbol,
        call_native_symbol, call_native_symbol_with_callback, requires_owned_native_call,
    },
};

const NUMBERS: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32",
    "f64",
];

fn symbol(name: &str) -> &'static str {
    rils_builtins::builtin(name)
        .unwrap()
        .member("default")
        .unwrap()
        .native_symbol
        .unwrap()
}

fn construct(name: &str, expected: Option<&Type>, arguments: Vec<Value>) -> Result<Value, String> {
    call_native_constructor_symbol(
        symbol(name),
        arguments,
        &NativeOwnedContext::default(),
        expected,
    )
    .expect("numeric default must have a generated constructor bridge")
}

#[test]
fn numeric_default_constructors_execute_their_rust_implementations() {
    macro_rules! integer {
        ($($ty:ty),* $(,)?) => {$(
            let ty = Type::from_primitive_name(stringify!($ty)).unwrap();
            let value = construct(stringify!($ty), Some(&ty), Vec::new()).unwrap();
            assert_eq!(Type::of_value(&value), Some(ty));
            assert!(value.is_copy());
            assert_eq!(value.get_cloned::<$ty>(), Ok(0));
        )*};
    }
    integer!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
    );
    macro_rules! float {
        ($($ty:ty),* $(,)?) => {$(
            let ty = Type::from_primitive_name(stringify!($ty)).unwrap();
            let value = construct(stringify!($ty), Some(&ty), Vec::new()).unwrap();
            assert_eq!(Type::of_value(&value), Some(ty));
            assert!(value.is_copy());
            let actual = value.get_cloned::<$ty>().unwrap();
            assert_eq!(actual, 0.0);
            assert!(actual.is_sign_positive());
        )*};
    }
    float!(f32, f64);
}

#[test]
fn numeric_default_constructors_reject_missing_or_mismatched_type_witnesses() {
    for name in NUMBERS {
        assert!(requires_owned_native_call(symbol(name)), "{name}");
        assert!(
            construct(name, None, Vec::new()).is_err(),
            "{name}: missing expected"
        );
        assert!(
            call_native_symbol(symbol(name), &[]).unwrap().is_err(),
            "{name}: borrowed call cannot supply the type context"
        );
        assert!(
            call_native_owned_symbol(symbol(name), Vec::new(), &NativeOwnedContext::default())
                .unwrap()
                .is_err(),
            "{name}: owned call without a witness"
        );
        for expected in [
            Type::Unknown,
            Type::Variable("T".into()),
            Type::String,
            Type::named(*name),
            Type::Named {
                name: (*name).into(),
                arguments: vec![Type::I32],
            },
            Type::named(format!("foreign::{name}")),
            Type::Reference {
                mutable: false,
                inner: Box::new(Type::from_primitive_name(name).unwrap()),
            },
        ] {
            assert!(
                construct(name, Some(&expected), Vec::new()).is_err(),
                "{name}: invalid witness {expected:?}"
            );
        }
        for other in NUMBERS {
            if name != other {
                let wrong = Type::from_primitive_name(other).unwrap();
                assert!(
                    construct(name, Some(&wrong), Vec::new()).is_err(),
                    "{name}: accepted {other} witness"
                );
            }
        }
        let expected = Type::from_primitive_name(name).unwrap();
        let extra = Value::from(rils_execution::value::native_i32(1));
        assert!(
            construct(name, Some(&expected), vec![extra]).is_err(),
            "{name}: extra argument"
        );
    }
}

#[test]
fn the_common_native_call_entry_preserves_numeric_factory_witnesses() {
    let context = NativeOwnedContext::default();
    for name in NUMBERS {
        let expected = Type::from_primitive_name(name).unwrap();
        let mut callback = |_: &Value, _: Vec<Value>| -> Result<Value, String> {
            panic!("numeric default must not invoke a script callback")
        };
        let value = call_native_symbol_with_callback(
            symbol(name),
            Vec::new(),
            &context,
            Some(&expected),
            &mut callback,
        )
        .unwrap()
        .unwrap();
        assert_eq!(Type::of_value(&value), Some(expected));
        assert!(
            call_native_symbol_with_callback(
                symbol(name),
                Vec::new(),
                &context,
                None,
                &mut callback,
            )
            .unwrap()
            .is_err(),
            "{name}: the common entry must not infer a missing witness"
        );
    }
}
