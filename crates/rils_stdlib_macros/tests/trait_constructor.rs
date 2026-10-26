extern crate self as constructor_fixture;
extern crate self as rils_stdlib;
extern crate self as rils_value;

pub use rils_syntax::Type;

#[path = "fixtures/trait_constructor.rs"]
#[macro_use]
mod fixture;
pub use fixture::Seeded;

#[path = "support/storage_schema.rs"]
mod storage_schema;

pub mod storage {
    pub use crate::storage_schema::{EntrySchema, EntryShape};
    pub struct OwnedSequence(pub usize);
}

impl fixture::SeedStorage for storage::OwnedSequence {
    fn seed() -> Self {
        Self(42)
    }
}

pub struct DynamicValue;

#[derive(Debug, PartialEq)]
pub struct Value(usize, Type);

mod runtime_builtins {
    pub struct NativeOwnedContext;
}

mod sequence_access {
    use super::*;

    pub fn construct_empty(
        arguments: Vec<Value>,
        schema: &storage::EntrySchema,
        _: &runtime_builtins::NativeOwnedContext,
        expected: Option<&Type>,
        call: impl FnOnce() -> storage::OwnedSequence,
    ) -> Result<Value, String> {
        if !arguments.is_empty() {
            return Err("constructor expects no arguments".into());
        }
        assert_eq!(schema.owner, "Seeded");
        assert_eq!(schema.parameters, 2);
        let expected = expected.ok_or("expected constructor result type")?;
        Ok(Value(call().0, expected.clone()))
    }
}

mod generated {
    pub mod seeded {
        use rils_stdlib_macros::decl_rils_native;
        seeded_definition!(decl_rils_native);
    }
}

#[test]
fn marked_default_calls_the_real_trait_body_and_preserves_the_result_type() {
    let rust_default = Seeded::<i32, bool>::default().into_storage();
    assert!(rust_default.is_empty());
    let symbol = "core::fixture::seeded::default";
    assert!(generated::seeded::is_constructor_symbol(symbol));
    assert!(!generated::seeded::is_owned_symbol(symbol));
    for arguments in [
        vec![Type::I32, Type::Bool],
        vec![Type::String, Type::Integer(rils_syntax::IntegerType::I64)],
    ] {
        let ty = Type::Named {
            name: "Seeded".into(),
            arguments,
        };
        assert_eq!(
            generated::seeded::call_constructor_symbol(
                symbol,
                vec![],
                &runtime_builtins::NativeOwnedContext,
                Some(&ty),
            ),
            Some(Ok(Value(42, ty)))
        );
    }
    assert!(
        generated::seeded::call_symbol(symbol, &[])
            .unwrap()
            .is_err()
    );
    assert_eq!(
        generated::seeded::call_owned_symbol(symbol, vec![], &runtime_builtins::NativeOwnedContext),
        None
    );
    assert_eq!(
        generated::seeded::call_constructor_symbol(
            "core::fixture::seeded::new",
            vec![],
            &runtime_builtins::NativeOwnedContext,
            None,
        ),
        None
    );
}

#[test]
fn declared_trait_constructor_keeps_the_generic_boundary_errors() {
    let symbol = "core::fixture::seeded::default";
    for (arguments, expected) in [
        (vec![], "expected constructor result type"),
        (
            vec![Value(0, Type::Unit)],
            "constructor expects no arguments",
        ),
    ] {
        assert_eq!(
            generated::seeded::call_constructor_symbol(
                symbol,
                arguments,
                &runtime_builtins::NativeOwnedContext,
                None,
            ),
            Some(Err(expected.into()))
        );
    }
}
