extern crate rils_stdlib as actual_stdlib;
extern crate self as rils_stdlib;

pub use actual_stdlib::native;

pub use rils_syntax::Type;

#[path = "fixtures/enum_factories.rs"]
#[macro_use]
pub mod fixture;

pub mod stdlib {
    pub mod option {
        pub use crate::fixture::Option;
    }
}

#[derive(Debug, PartialEq)]
pub struct Value(Type);

mod runtime_builtins {
    pub struct NativeOwnedContext;
    pub type NativeCallError<E> = E;
    pub type NativeCallback<'a, E> = dyn FnMut() -> Result<(), E> + 'a;

    pub mod sum_native {
        pub struct SumBridge(crate::Type);

        impl SumBridge {
            pub fn from_expected(
                expected: Option<&crate::Type>,
                owner: &str,
                _: &super::NativeOwnedContext,
            ) -> Result<Self, String> {
                match (owner, expected) {
                    ("Option", Some(ty @ crate::Type::Option(_))) if ty.is_concrete_type() => {
                        Ok(Self(ty.clone()))
                    }
                    _ => Err("invalid sum witness".into()),
                }
            }

            pub fn export_option(
                &mut self,
                value: crate::fixture::Option<crate::Value>,
                item: Option<usize>,
            ) -> Result<crate::Value, String> {
                assert!(item.is_none());
                assert!(matches!(value, crate::fixture::Option::None));
                Ok(crate::Value(self.0.clone()))
            }
        }
    }

    #[allow(dead_code, unused_variables)]
    pub mod generated {
        mod bridge {
            use rils_stdlib_macros::decl_rils_native;
            option_definition!(decl_rils_native);
        }
        pub use bridge::*;
    }
}

macro_rules! source {
    ($($tokens:tt)*) => { const SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* }; };
}
option_definition!(source);

#[test]
fn enum_factories_execute_trait_bodies_without_a_default_name_rule() {
    use runtime_builtins::{NativeOwnedContext, generated};
    fixture::CALLS.store(0, std::sync::atomic::Ordering::SeqCst);
    let ty = Type::Option(Box::new(Type::String));
    for symbol in [
        "core::option::option::Default::default",
        "core::option::option::Factory::make",
    ] {
        assert!(generated::is_constructor_symbol(symbol));
        let value =
            generated::call_constructor_symbol(symbol, vec![], &NativeOwnedContext, Some(&ty))
                .unwrap()
                .unwrap();
        assert_eq!(value, Value(ty.clone()));
    }
    assert_eq!(fixture::CALLS.load(std::sync::atomic::Ordering::SeqCst), 4);
    assert!(!generated::is_constructor_symbol(
        "core::option::option::make"
    ));
    assert!(!generated::is_owned_symbol(
        "core::option::option::Default::default"
    ));
    assert!(
        generated::call_constructor_symbol(
            "core::option::option::Default::default",
            vec![],
            &NativeOwnedContext,
            None
        )
        .unwrap()
        .is_err()
    );
    assert!(
        generated::call_constructor_symbol(
            "core::option::option::Default::default",
            vec![Value(ty.clone())],
            &NativeOwnedContext,
            Some(&ty)
        )
        .unwrap()
        .is_err()
    );
    assert_eq!(fixture::CALLS.load(std::sync::atomic::Ordering::SeqCst), 4);
}

#[test]
fn enum_factory_source_keeps_each_trait_identity() {
    use rils_syntax::{ast::Stmt, lex, parser::parse_builtin_declarations};
    let program = parse_builtin_declarations(lex(SOURCE).unwrap()).unwrap();
    let traits = program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Stmt::Impl {
                trait_name: Some(name),
                methods,
                ..
            } => Some((name.as_str(), methods[0].name.as_str())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(traits, [("Default", "default"), ("Factory", "make")]);
}
