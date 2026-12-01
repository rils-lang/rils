extern crate rils_stdlib as actual_stdlib;
extern crate self as rils_stdlib;
pub use actual_stdlib::native;
#[path = "support/output.rs"]
mod output_context;

pub use rils_syntax::{FloatType, IntegerType, Type};

#[path = "fixtures/primitive_traits.rs"]
#[macro_use]
pub mod fixture;

pub mod stdlib {
    pub use crate::fixture::{float, integer};
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    I16(i16),
    U16(u16),
    U32(u32),
    F32(f32),
}

#[allow(dead_code)]
mod host_value {
    pub trait RilsHostType: Sized {
        type Native;
        fn from_native(value: Self::Native) -> Self;
        fn as_native_ref(value: &Self::Native) -> &Self;
        fn with_leaf_ref<R>(
            leaf: &rils_value::NativeLeafRef<'_>,
            callback: impl FnOnce(&Self) -> R,
        ) -> Result<R, String>;
    }
}

mod runtime_builtins {
    pub struct NativeOwnedContext;
    pub mod input {
        pub fn copy<T: crate::host_value::RilsHostType + Copy>(
            value: &crate::Value,
        ) -> Result<T, String> {
            let native = match value {
                crate::Value::I16(v) => crate::output_context::encode(*v),
                crate::Value::U16(v) => crate::output_context::encode(*v),
                crate::Value::U32(v) => crate::output_context::encode(*v),
                crate::Value::F32(v) => crate::output_context::encode(*v),
            }?;
            T::with_leaf_ref(&native.view().leaf()?, |value| *value)
        }
    }
    pub type NativeCallError<E> = E;
    pub type NativeCallback<'a, E> = dyn FnMut() -> Result<(), E> + 'a;
    pub fn requires_native_callback(_: &str) -> bool {
        false
    }

    pub mod output {
        pub fn value<T: crate::native::bridge::NativeOutput>(
            value: T,
        ) -> Result<crate::Value, String> {
            use rils_syntax::{FloatType, IntegerType, Type};
            let value = crate::output_context::encode(value)?;
            match value.descriptor().rils_type() {
                Type::Integer(IntegerType::I16) => value.into_rust::<i16>().map(crate::Value::I16),
                Type::Integer(IntegerType::U32) => value.into_rust::<u32>().map(crate::Value::U32),
                Type::Float(FloatType::F32) => value.into_rust::<f32>().map(crate::Value::F32),
                _ => return Err("unexpected native output".into()),
            }
            .map_err(|failure| failure.1)
        }
    }
}

impl host_value::RilsHostType for u16 {
    type Native = Self;
    fn from_native(value: Self) -> Self {
        value
    }
    fn as_native_ref(value: &Self) -> &Self {
        value
    }
    fn with_leaf_ref<R>(
        leaf: &rils_value::NativeLeafRef<'_>,
        call: impl FnOnce(&Self) -> R,
    ) -> Result<R, String> {
        leaf.with_rust(call)
    }
}

macro_rules! conversion {
    ($module:ident, $primitive:ident, $variant:ident) => {
        impl native::bridge::NativeOutput for stdlib::$module::Number<$primitive> {
            fn output_type() -> Type {
                <$primitive as native::bridge::NativeOutput>::output_type()
            }
            fn prepare(
                context: &impl native::bridge::OutputContext,
            ) -> Result<native::bridge::OutputPlan<Self>, String> {
                let raw = context.plan::<$primitive>()?;
                Ok(native::bridge::OutputPlan::new(
                    raw.layout()?,
                    move |value: Self, _| raw.encode(value.0),
                ))
            }
        }
        impl host_value::RilsHostType for stdlib::$module::Number<$primitive> {
            type Native = Self;
            fn from_native(value: Self) -> Self {
                value
            }
            fn as_native_ref(value: &Self) -> &Self {
                value
            }
            fn with_leaf_ref<R>(
                leaf: &rils_value::NativeLeafRef<'_>,
                call: impl FnOnce(&Self) -> R,
            ) -> Result<R, String> {
                leaf.with_rust::<$primitive, _>(|value| call(&Self(*value)))
            }
        }
    };
}
conversion!(integer, i16, I16);
conversion!(integer, u32, U32);
conversion!(float, f32, F32);

#[allow(dead_code, unused_variables)]
mod integer_calls {
    use rils_stdlib_macros::native_call_registry;
    integer_definition!(native_call_registry);
}

#[allow(dead_code, unused_variables)]
mod float_calls {
    use rils_stdlib_macros::native_call_registry;
    float_definition!(native_call_registry);
}

macro_rules! source {
    ($($tokens:tt)*) => { const SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* }; };
}
integer_definition!(source);

#[test]
fn concrete_trait_calls_run_the_real_rust_body_and_preserve_trait_identity() {
    assert_eq!(stdlib::integer::Number::<i16>::default().0, 7);
    assert_eq!(stdlib::float::Number::<f32>::default().0, 2.5);
    assert_eq!(stdlib::integer::Number::<i16>::make(10).0, 110);
    assert_eq!(
        integer_calls::call_owned_symbol(
            "core::integer::i16::make",
            vec![Value::U16(10)],
            &runtime_builtins::NativeOwnedContext,
        ),
        Some(Ok(Value::I16(110))),
    );
    for (symbol, arguments, ty, expected) in [
        (
            "core::integer::i16::Default::default",
            vec![],
            Type::Integer(IntegerType::I16),
            Value::I16(7),
        ),
        (
            "core::integer::u32::Default::default",
            vec![],
            Type::Integer(IntegerType::U32),
            Value::U32(7),
        ),
        (
            "core::integer::i16::Factory::make",
            vec![Value::U16(10)],
            Type::Integer(IntegerType::I16),
            Value::I16(11),
        ),
        (
            "core::integer::u32::Factory::make",
            vec![Value::U16(20)],
            Type::Integer(IntegerType::U32),
            Value::U32(21),
        ),
        (
            "core::integer::u32::Factory::repack",
            vec![Value::U32(40)],
            Type::Integer(IntegerType::U32),
            Value::U32(42),
        ),
    ] {
        assert!(integer_calls::is_constructor_symbol(symbol));
        assert_eq!(
            integer_calls::call_constructor_symbol(
                symbol,
                arguments,
                &runtime_builtins::NativeOwnedContext,
                Some(&ty)
            ),
            Some(Ok(expected))
        );
    }
    assert_eq!(
        float_calls::call_constructor_symbol(
            "core::float::f32::Default::default",
            vec![],
            &runtime_builtins::NativeOwnedContext,
            Some(&Type::Float(FloatType::F32))
        ),
        Some(Ok(Value::F32(2.5)))
    );
    assert_eq!(
        integer_calls::call_constructor_symbol(
            "core::integer::i16::make",
            vec![],
            &runtime_builtins::NativeOwnedContext,
            None
        ),
        None
    );
}

#[test]
fn constructor_identity_arity_and_payload_types_are_checked_before_execution() {
    let symbol = "core::integer::i16::Default::default";
    for expected in [
        None,
        Some(Type::Integer(IntegerType::U32)),
        Some(Type::Named {
            name: "i16".into(),
            arguments: vec![],
        }),
    ] {
        assert!(
            integer_calls::call_constructor_symbol(
                symbol,
                vec![],
                &runtime_builtins::NativeOwnedContext,
                expected.as_ref()
            )
            .unwrap()
            .unwrap_err()
            .contains("expects result type")
        );
    }
    assert!(
        integer_calls::call_constructor_symbol(
            symbol,
            vec![Value::I16(0)],
            &runtime_builtins::NativeOwnedContext,
            Some(&Type::Integer(IntegerType::I16))
        )
        .unwrap()
        .unwrap_err()
        .contains("expects 0 arguments")
    );
    for (symbol, arguments, error) in [
        (
            "core::integer::i16::Factory::make",
            vec![],
            "expects 1 arguments",
        ),
        (
            "core::integer::i16::Factory::make",
            vec![Value::I16(1)],
            "native leaf is not u16",
        ),
        (
            "core::integer::i16::Factory::repack",
            vec![Value::U32(1)],
            "native leaf is not i16",
        ),
    ] {
        assert!(
            integer_calls::call_constructor_symbol(
                symbol,
                arguments,
                &runtime_builtins::NativeOwnedContext,
                Some(&Type::Integer(IntegerType::I16))
            )
            .unwrap()
            .unwrap_err()
            .contains(error)
        );
    }
    assert!(!integer_calls::is_constructor_symbol(
        "core::integer::f32::Default::default"
    ));
}

#[test]
fn generated_declarations_keep_concrete_owners_and_trait_members() {
    use rils_syntax::{ast::Stmt, lex, parser::parse_builtin_declarations};
    let parsed = parse_builtin_declarations(lex(SOURCE).unwrap()).unwrap();
    let implementations = parsed
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl {
                trait_name,
                methods,
                ..
            } => Some((trait_name.as_deref(), methods)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(implementations.len(), 9);
    for (_, methods) in implementations
        .iter()
        .filter(|(name, _)| *name == Some("Default"))
    {
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].name, "default");
        assert_eq!(methods[0].return_type.as_ref().unwrap().to_string(), "Self");
    }
    assert_eq!(
        implementations
            .iter()
            .filter(|(name, _)| *name == Some("Factory"))
            .count(),
        2
    );
}

#[test]
fn explicit_instances_limit_rust_source_and_native_registration() {
    // The fixture also has two disjoint Factory impls of the same trait.
    assert_eq!((-stdlib::integer::Number(12i16)).0, -12);
    assert!(SOURCE.contains("impl Neg for i16"));
    assert!(!SOURCE.contains("impl Neg for u32"));
    assert!(integer_calls::is_owned_symbol(
        "core::integer::i16::Neg::neg"
    ));
    assert!(!integer_calls::is_owned_symbol(
        "core::integer::u32::Neg::neg"
    ));
    assert_eq!(
        integer_calls::call_owned_symbol(
            "core::integer::i16::Neg::neg",
            vec![Value::I16(12)],
            &runtime_builtins::NativeOwnedContext,
        ),
        Some(Ok(Value::I16(-12)))
    );
    assert_eq!(
        integer_calls::call_owned_symbol(
            "core::integer::u32::Neg::neg",
            vec![Value::U32(12)],
            &runtime_builtins::NativeOwnedContext,
        ),
        None
    );
}

#[test]
fn consuming_trait_bridge_uses_the_body_and_returns_explicit_failures() {
    let symbol = "core::integer::i16::Accumulate::accumulate";
    assert!(integer_calls::is_owned_symbol(symbol));
    assert!(!integer_calls::is_constructor_symbol(symbol));
    for (arguments, expected) in [
        (vec![Value::I16(20), Value::I16(22)], Ok(Value::I16(42))),
        (
            vec![Value::I16(i16::MAX), Value::I16(1)],
            Err("fixture overflow".into()),
        ),
        (
            vec![Value::U32(20), Value::I16(22)],
            Err("native leaf is not i16".into()),
        ),
    ] {
        assert_eq!(
            integer_calls::call_owned_symbol(
                symbol,
                arguments,
                &runtime_builtins::NativeOwnedContext
            ),
            Some(expected)
        );
    }
    assert!(
        integer_calls::call_owned_symbol(symbol, vec![], &runtime_builtins::NativeOwnedContext)
            .unwrap()
            .unwrap_err()
            .contains("expects 2 arguments")
    );
    assert!(SOURCE.contains("type Output = Self"));
}
