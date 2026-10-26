use rils_bytecode::{BytecodeModule, compile};
use rils_execution::{Type, Value};

fn assert_backends(name: &str, source: &str, expected: Type, check: impl Fn(&Value)) {
    let interpreted = rils_runtime::eval_value(source)
        .unwrap_or_else(|error| panic!("{name}, interpreter: {error}"));
    let module = compile(source).unwrap_or_else(|error| panic!("{name}, compile: {error}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    let executed = module
        .execute_value()
        .unwrap_or_else(|error| panic!("{name}, VM: {error}"));
    let reloaded = loaded
        .execute_value()
        .unwrap_or_else(|error| panic!("{name}, loaded VM: {error}"));
    for (backend, value) in [
        ("interpreter", interpreted),
        ("VM", executed),
        ("loaded VM", reloaded),
    ] {
        assert_eq!(
            Type::of_value(&value),
            Some(expected.clone()),
            "{name}, {backend}"
        );
        assert!(
            value.is_copy(),
            "{name}, {backend}: numeric defaults remain Copy"
        );
        check(&value);
    }
}

#[test]
fn every_integer_default_retains_its_native_width_and_zero_value() {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {$(
            assert_backends(
                stringify!($ty),
                include_str!(concat!("fixtures/numeric_defaults/", stringify!($ty), ".rils")),
                Type::from_primitive_name(stringify!($ty)).unwrap(),
                |value| assert_eq!(value.get_cloned::<$ty>(), Ok(0)),
            );
        )*};
    }
    check!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
    );
}

#[test]
fn float_defaults_are_positive_zero_with_the_declared_width() {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {$(
            assert_backends(
                stringify!($ty),
                include_str!(concat!("fixtures/numeric_defaults/", stringify!($ty), ".rils")),
                Type::from_primitive_name(stringify!($ty)).unwrap(),
                |value| {
                    let actual = value.get_cloned::<$ty>().unwrap();
                    assert_eq!(actual, 0.0);
                    assert!(actual.is_sign_positive());
                },
            );
        )*};
    }
    check!(f32, f64);
}

#[test]
fn numeric_default_preserves_type_and_trait_aliases() {
    assert_backends(
        "aliases",
        include_str!("fixtures/numeric_defaults/aliases.rils"),
        Type::Bool,
        |value| assert_eq!(value.get_cloned::<bool>(), Ok(true)),
    );
}

#[test]
fn numeric_defaults_compose_in_tuples_arrays_and_derived_fields() {
    assert_backends(
        "nested",
        include_str!("fixtures/numeric_defaults/nested.rils"),
        Type::Bool,
        |value| assert_eq!(value.get_cloned::<bool>(), Ok(true)),
    );
}

#[test]
fn numeric_defaults_satisfy_generic_parameter_bounds() {
    assert_backends(
        "bounds",
        include_str!("fixtures/numeric_defaults/bounds.rils"),
        Type::Bool,
        |value| assert_eq!(value.get_cloned::<bool>(), Ok(true)),
    );
}
