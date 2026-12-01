extern crate rils_stdlib as actual_stdlib;
extern crate self as rils_stdlib;
pub use actual_stdlib::native;
#[path = "support/output.rs"]
mod output_context;

#[path = "fixtures/string_traits.rs"]
#[macro_use]
mod fixture;

pub mod stdlib {
    pub mod string {
        pub use crate::fixture::String;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(fixture::String),
    Usize(usize),
}

mod host_value {
    pub use with_rust_value as with_host_value;
    pub fn with_rust_value<T: 'static, R>(
        value: &crate::Value,
        call: impl FnOnce(&T) -> R,
    ) -> Result<R, String> {
        let value: &dyn std::any::Any = match value {
            crate::Value::Text(value) => value,
            crate::Value::Usize(value) => value,
        };
        value
            .downcast_ref::<T>()
            .map(call)
            .ok_or("wrong native type".into())
    }
}

mod runtime_builtins {
    pub struct NativeOwnedContext;
    pub mod input {
        pub fn copy<T: Copy + 'static>(value: &crate::Value) -> Result<T, String> {
            crate::host_value::with_rust_value(value, |value| *value)
        }
        pub fn owned<T: crate::native::bridge::NativeInput>(
            value: crate::Value,
        ) -> Result<T, String> {
            let value = match value {
                crate::Value::Text(value) => crate::output_context::encode(value),
                crate::Value::Usize(value) => crate::output_context::encode(value),
            }?;
            T::decode(value)
        }
    }
    pub mod output {
        pub fn value<T: crate::native::bridge::NativeOutput>(
            value: T,
        ) -> Result<crate::Value, String> {
            let value = crate::output_context::encode(value)?;
            if value.descriptor().rils_type() == &rils_syntax::Type::String {
                value
                    .into_rust::<crate::fixture::String>()
                    .map(crate::Value::Text)
            } else {
                value.into_rust::<usize>().map(crate::Value::Usize)
            }
            .map_err(|failure| failure.1)
        }
    }
}

impl native::bridge::NativeOutput for fixture::String {
    fn output_type() -> rils_syntax::Type {
        rils_syntax::Type::String
    }
    fn prepare(
        _: &impl native::bridge::OutputContext,
    ) -> Result<native::bridge::OutputPlan<Self>, String> {
        Ok(native::bridge::OutputPlan::new(
            rils_value::DynamicLayout::of::<Self>(Self::output_type()),
            |value, layout| rils_value::DynamicValue::from_rust(layout, value),
        ))
    }
}

impl native::bridge::NativeInput for fixture::String {
    fn input_type() -> rils_syntax::Type {
        rils_syntax::Type::String
    }
    fn decode(value: rils_value::DynamicValue) -> Result<Self, String> {
        value.into_rust().map_err(|failure| failure.1)
    }
}

mod generated {
    use rils_stdlib_macros::decl_rils_native;
    string_definition!(decl_rils_native);
}

macro_rules! source {
    ($($tokens:tt)*) => {
        const SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* };
    };
}
string_definition!(source);

fn text(value: &str) -> Value {
    Value::Text(fixture::String(value.into()))
}

#[test]
fn static_trait_calls_execute_the_rust_body_without_a_method_name_rule() {
    for (symbol, arguments, expected) in [
        (
            "core::string::string::Default::default",
            vec![],
            text("fixture-default"),
        ),
        (
            "core::string::string::Factory::create",
            vec![],
            text("trait-factory"),
        ),
        (
            "core::string::string::Factory::from_count",
            vec![Value::Usize(3)],
            text("xxx"),
        ),
        (
            "core::string::string::create",
            vec![],
            text("inherent-factory"),
        ),
    ] {
        assert_eq!(call(symbol, &arguments), Some(Ok(expected)));
    }
    assert_eq!(call("core::string::string::missing", &[]), None);
}

#[test]
fn shared_trait_and_inherent_methods_keep_their_own_identity_and_argument_conversion() {
    let receiver = text("abc");
    for (symbol, expected) in [
        ("core::string::string::measure", 3),
        ("core::string::string::Factory::measure", 103),
    ] {
        assert_eq!(
            call(symbol, std::slice::from_ref(&receiver)),
            Some(Ok(Value::Usize(expected))),
        );
    }
    let arguments = [receiver, text("de")];
    assert_eq!(
        call("core::string::string::append", &arguments),
        Some(Ok(text("abcde"))),
    );
    assert_eq!(arguments, [text("abc"), text("de")]);
}

#[test]
fn associated_and_shared_calls_validate_their_own_arity_and_types() {
    for (symbol, arguments, error) in [
        (
            "core::string::string::Default::default",
            vec![text("extra")],
            "expects 0 arguments",
        ),
        (
            "core::string::string::Factory::from_count",
            vec![],
            "expects 1 arguments",
        ),
        (
            "core::string::string::measure",
            vec![],
            "expects 1 arguments",
        ),
        (
            "core::string::string::Factory::from_count",
            vec![text("wrong")],
            "wrong native type",
        ),
        (
            "core::string::string::measure",
            vec![Value::Usize(1)],
            "wrong native type",
        ),
    ] {
        assert!(
            call(symbol, &arguments)
                .unwrap()
                .unwrap_err()
                .contains(error)
        );
    }
}

#[test]
fn generated_source_keeps_multiple_methods_in_their_declared_trait_impl() {
    use rils_syntax::{ast::Stmt, lex, parser::parse_builtin_declarations};

    let source = parse_builtin_declarations(lex(SOURCE).unwrap()).unwrap();
    let implementations = source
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
    assert_eq!(implementations.len(), 3);
    for (name, expected) in [
        (None, vec!["create", "measure", "append"]),
        (Some("Default"), vec!["default"]),
        (Some("Factory"), vec!["create", "from_count", "measure"]),
    ] {
        let (_, methods) = implementations
            .iter()
            .find(|(found, _)| *found == name)
            .unwrap();
        assert_eq!(
            methods
                .iter()
                .map(|method| method.name.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

fn call(symbol: &str, arguments: &[Value]) -> Option<Result<Value, String>> {
    if generated::is_owned_symbol(symbol) {
        generated::call_owned_symbol(
            symbol,
            arguments.to_vec(),
            &runtime_builtins::NativeOwnedContext,
        )
    } else {
        generated::call_symbol(symbol, arguments)
    }
}
