use std::{cell::Cell, rc::Rc};

use rils_runtime::{Engine, Type, Value};

#[test]
fn declared_impl_bodies_share_method_qualified_bound_and_for_dispatch() {
    let source = include_str!("fixtures/builtin_impl_dispatch/call_forms.rils");
    assert_eq!(
        Engine::new().eval_value(source).unwrap(),
        Value::from(rils_execution::value::native_bool(true)),
    );
}

#[test]
fn declared_impl_selection_preserves_inherent_priority_and_trait_identity() {
    let source = include_str!("fixtures/builtin_impl_dispatch/identity.rils");
    assert_eq!(
        Engine::new().eval_value(source).unwrap(),
        Value::from(rils_execution::value::native_bool(true)),
    );
}

#[test]
fn implementation_coherence_keeps_declarations_from_previous_evaluations_local() {
    let mut engine = Engine::new();
    engine
        .eval_value(include_str!(
            "fixtures/builtin_impl_dispatch/session_declarations.rils"
        ))
        .unwrap();
    assert_eq!(
        engine
            .eval_value(include_str!(
                "fixtures/builtin_impl_dispatch/session_implementations.rils"
            ))
            .unwrap(),
        Value::from(rils_execution::value::native_bool(true)),
    );
}

#[test]
fn declared_impls_do_not_consume_referents_or_reuse_moved_receivers() {
    for source in [
        include_str!("fixtures/builtin_impl_dispatch/borrowed_receiver.rils"),
        include_str!("fixtures/builtin_impl_dispatch/moved_receiver.rils"),
        include_str!("fixtures/builtin_impl_dispatch/reused_bound_method.rils"),
        include_str!("fixtures/builtin_impl_dispatch/ambiguous.rils"),
    ] {
        assert!(Engine::new().eval_value(source).is_err(), "{source}");
    }
}

struct HostCursor {
    position: i32,
    drops: Rc<Cell<usize>>,
}

impl Drop for HostCursor {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

#[test]
fn runtime_only_methods_cannot_establish_a_source_trait_implementation() {
    use rils_execution::value::{NativeObject, NativeType, storage::TypedStorageContext};

    for source in [
        include_str!("fixtures/builtin_impl_dispatch/native_method.rils"),
        include_str!("fixtures/builtin_impl_dispatch/native_for.rils"),
    ] {
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(
            NativeType::new::<HostCursor>(Type::named("HostCursor")).register_method(
                "Iterator::next",
                |call| {
                    call.receiver_mut::<HostCursor, _>(|cursor| {
                        let item = (cursor.position < 2).then(|| {
                            cursor.position += 1;
                            Value::from(rils_execution::value::native_i32(cursor.position))
                        });
                        TypedStorageContext::new(&[], &[])
                            .construct_option(&Type::Option(Box::new(Type::I32)), item)
                    })?
                },
            ),
        );
        let captured_drops = drops.clone();
        let mut engine = Engine::new();
        engine
            .register_module_typed_function(
                "host",
                "cursor",
                vec![],
                Type::named("HostCursor"),
                move |_| {
                    NativeObject::new(
                        descriptor.clone(),
                        HostCursor {
                            position: 0,
                            drops: captured_drops.clone(),
                        },
                    )
                    .map(Value::Native)
                },
            )
            .unwrap();
        let error = engine.eval_value(source).unwrap_err().to_string();
        let expected = if source.contains(".next(") {
            "cannot resolve member"
        } else {
            "does not implement"
        };
        assert!(
            error.contains(expected) && error.contains("HostCursor"),
            "{error}"
        );
        assert_eq!(
            drops.get(),
            0,
            "static rejection must precede the host call"
        );
    }
}
