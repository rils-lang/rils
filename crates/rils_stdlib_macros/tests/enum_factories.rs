extern crate rils_stdlib as actual_stdlib;
extern crate self as rils_stdlib;

pub use actual_stdlib::native;

pub use rils_syntax::Type;

#[path = "fixtures/enum_factories.rs"]
#[macro_use]
pub mod fixture;

pub mod stdlib {
    pub mod option {
        pub use crate::fixture::{__rils_bound_option, Option};
    }
}

pub type Value = rils_value::DynamicValue;

mod runtime_builtins {
    pub struct MemberSite;
    impl MemberSite {
        pub const fn new(_: &'static str) -> Self {
            Self
        }
    }
    pub struct NativeOwnedContext;
    pub type NativeCallError<E> = E;
    pub type NativeCallback<'a, E> = dyn FnMut() -> Result<(), E> + 'a;

    pub mod enum_call {
        use crate::native::bridge::{BoundContext, BoundNative, BoundPlan, BoundPlans};
        use rils_value::DynamicLayout;
        use std::rc::Rc;

        pub struct Call {
            layout: Rc<DynamicLayout>,
            plans: BoundPlans,
        }
        impl Call {
            pub fn prepare(
                _: &super::MemberSite,
                _: &[crate::Value],
                _: &super::NativeOwnedContext,
                expected: Option<&crate::Type>,
            ) -> Result<Self, String> {
                let expected = expected.ok_or("missing enum witness")?;
                let layout =
                    DynamicLayout::option(DynamicLayout::of::<String>(crate::Type::String))?;
                if expected != layout.rils_type() {
                    return Err("invalid enum witness".into());
                }
                Ok(Self {
                    layout,
                    plans: BoundPlans::default(),
                })
            }
            pub fn result_type(&self) -> &crate::Type {
                self.layout.rils_type()
            }
            pub fn plan<T: BoundNative>(
                &self,
                _: &crate::Type,
            ) -> Result<Rc<BoundPlan<T>>, String> {
                BoundContext::plan(self, self.layout.clone())
            }
            pub fn encode_with<T: BoundNative>(
                &self,
                value: T,
                plan: &BoundPlan<T>,
            ) -> Result<crate::Value, String> {
                plan.encode(value)
            }
        }
        impl BoundContext for Call {
            fn plan<T: BoundNative>(
                &self,
                layout: Rc<DynamicLayout>,
            ) -> Result<Rc<BoundPlan<T>>, String> {
                self.plans.plan(layout, self)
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
        assert_eq!(value.descriptor().rils_type(), &ty);
        assert!(!value.view().option_is_some().unwrap());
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
            vec![
                rils_value::DynamicValue::from_rust(
                    rils_value::DynamicLayout::copy_of::<i32>(Type::I32),
                    1_i32
                )
                .unwrap()
            ],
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
