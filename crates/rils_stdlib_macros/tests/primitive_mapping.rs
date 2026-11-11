extern crate rils_stdlib as actual_stdlib;
extern crate self as rils_stdlib;
pub use actual_stdlib::native;
#[path = "support/output.rs"]
mod output_context;
pub use rils_syntax::Type;

#[path = "fixtures/primitive_mapping.rs"]
#[macro_use]
pub mod fixture;

#[derive(Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Char(char),
    Unit,
}

mod runtime_builtins {
    pub struct NativeOwnedContext;
    pub mod output {
        pub fn value<T: crate::native::bridge::NativeOutput>(
            value: T,
        ) -> Result<crate::Value, String> {
            let value = crate::output_context::encode(value)?;
            match value.descriptor().rils_type() {
                rils_syntax::Type::Bool => value.into_rust::<bool>().map(crate::Value::Bool),
                rils_syntax::Type::Char => value.into_rust::<char>().map(crate::Value::Char),
                rils_syntax::Type::Unit => value.into_rust::<()>().map(|_| crate::Value::Unit),
                _ => return Err("unexpected native output".into()),
            }
            .map_err(|failure| failure.1)
        }
    }
    pub mod native_value {
        use crate::Value;
        pub trait NativeValue: Sized {
            fn from_value(value: &Value) -> Result<Self, String>;
        }
        impl NativeValue for bool {
            fn from_value(value: &Value) -> Result<Self, String> {
                match value {
                    Value::Bool(value) => Ok(*value),
                    _ => Err("expected bool".into()),
                }
            }
        }
        impl NativeValue for char {
            fn from_value(value: &Value) -> Result<Self, String> {
                match value {
                    Value::Char(value) => Ok(*value),
                    _ => Err("expected char".into()),
                }
            }
        }
        impl NativeValue for () {
            fn from_value(value: &Value) -> Result<Self, String> {
                match value {
                    Value::Unit => Ok(()),
                    _ => Err("expected unit".into()),
                }
            }
        }
    }
}

mod flag {
    use rils_stdlib_macros::decl_rils_native;
    flag_definition!(decl_rils_native);
}
mod character {
    use rils_stdlib_macros::decl_rils_native;
    character_definition!(decl_rils_native);
}
mod empty {
    use rils_stdlib_macros::decl_rils_native;
    empty_definition!(decl_rils_native);
}

#[test]
fn mapped_factories_execute_rust_bodies_and_preserve_trait_identity() {
    let context = runtime_builtins::NativeOwnedContext;
    assert!(flag::is_constructor_symbol(
        "core::primitive::flag::Default::default"
    ));
    let value = flag::call_constructor_symbol(
        "core::primitive::flag::Default::default",
        vec![],
        &context,
        Some(&Type::Bool),
    )
    .unwrap()
    .unwrap();
    assert_eq!(value, Value::Bool(true));
    let value = flag::call_constructor_symbol(
        "core::primitive::flag::Factory::make",
        vec![value, Value::Bool(true)],
        &context,
        Some(&Type::Bool),
    )
    .unwrap()
    .unwrap();
    assert_eq!(value, Value::Bool(false));
    assert!(!flag::is_constructor_symbol("core::primitive::flag::make"));
    assert!(character::is_constructor_symbol(
        "core::primitive::character::Default::default"
    ));
    assert_eq!(
        character::call_constructor_symbol(
            "core::primitive::character::Default::default",
            vec![],
            &context,
            Some(&Type::Char)
        )
        .unwrap()
        .unwrap(),
        Value::Char('x')
    );
    assert!(empty::is_constructor_symbol(
        "core::primitive::empty::Default::default"
    ));
    assert_eq!(
        empty::call_constructor_symbol(
            "core::primitive::empty::Default::default",
            vec![],
            &context,
            Some(&Type::Unit)
        )
        .unwrap()
        .unwrap(),
        Value::Unit
    );
    for (arguments, expected) in [
        (vec![], None),
        (vec![], Some(Type::Char)),
        (vec![Value::Bool(false)], Some(Type::Bool)),
    ] {
        assert!(
            flag::call_constructor_symbol(
                "core::primitive::flag::Default::default",
                arguments,
                &context,
                expected.as_ref()
            )
            .unwrap()
            .is_err()
        );
    }
    assert!(
        flag::call_constructor_symbol(
            "core::primitive::flag::Factory::make",
            vec![Value::Char('x'), Value::Bool(true)],
            &context,
            Some(&Type::Bool)
        )
        .unwrap()
        .is_err()
    );
    assert_eq!(fixture::CALLS.load(std::sync::atomic::Ordering::SeqCst), 7);
}

#[test]
fn mapped_owned_methods_use_declared_conversion_and_validate_arguments() {
    let symbol = "core::primitive::flag::Not::not";
    assert!(flag::is_owned_symbol(symbol));
    assert!(!flag::is_constructor_symbol(symbol));
    for value in [false, true] {
        assert_eq!(
            flag::call_owned_symbol(
                symbol,
                vec![Value::Bool(value)],
                &runtime_builtins::NativeOwnedContext
            ),
            Some(Ok(Value::Bool(!value)))
        );
    }
    for arguments in [
        vec![],
        vec![Value::Char('x')],
        vec![Value::Bool(false), Value::Bool(true)],
    ] {
        assert!(
            flag::call_owned_symbol(symbol, arguments, &runtime_builtins::NativeOwnedContext)
                .unwrap()
                .is_err()
        );
    }
}
