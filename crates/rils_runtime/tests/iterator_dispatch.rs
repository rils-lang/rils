use std::{cell::Cell, rc::Rc};

use rils_execution::value::{NativeObject, NativeType, storage::TypedStorageContext};
use rils_runtime::{Engine, Type, Value};

struct Cursor {
    calls: Rc<Cell<usize>>,
    drops: Rc<Cell<usize>>,
    fail_at: Option<usize>,
}

impl Drop for Cursor {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

#[test]
fn qualified_native_next_keeps_errors_and_cursor_ownership() {
    for (source, fail_at, expected_calls, expected_error) in [
        (
            include_str!("fixtures/iterator_dispatch/native_complete.rils"),
            None,
            4,
            false,
        ),
        (
            include_str!("fixtures/iterator_dispatch/native_break.rils"),
            None,
            1,
            false,
        ),
        (
            include_str!("fixtures/iterator_dispatch/native_complete.rils"),
            Some(1),
            2,
            true,
        ),
    ] {
        let calls = Rc::new(Cell::new(0));
        let drops = Rc::new(Cell::new(0));
        let descriptor = Rc::new(
            NativeType::new::<Cursor>(Type::named("Cursor"))
                .register_method("Iterator::next", |call| {
                    call.receiver_mut::<Cursor, _>(|cursor| {
                        let current = cursor.calls.get();
                        cursor.calls.set(current + 1);
                        if cursor.fail_at == Some(current) {
                            return Err("cursor advancement failed".to_owned());
                        }
                        let item = (current < 3)
                            .then(|| Value::from(rils_execution::value::native_i32(1)));
                        TypedStorageContext::new(&[], &[])
                            .construct_option(&Type::Option(Box::new(Type::I32)), item)
                    })?
                })
                .register_method("next", |_| Err("unqualified next must not run".to_owned())),
        );
        let mut engine = Engine::new();
        let counts = (calls.clone(), drops.clone());
        engine
            .register_module_function("host", "cursor", 0, 0, move |_| {
                NativeObject::new(
                    descriptor.clone(),
                    Cursor {
                        calls: counts.0.clone(),
                        drops: counts.1.clone(),
                        fail_at,
                    },
                )
                .map(Value::Native)
            })
            .unwrap();
        let result = engine.eval_value(source);
        if expected_error {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("cursor advancement failed")
            );
        } else {
            assert_eq!(result.unwrap().get_cloned::<bool>(), Ok(true));
        }
        assert_eq!(calls.get(), expected_calls);
        assert_eq!(
            drops.get(),
            1,
            "bound next must not retain a finished cursor"
        );
    }
}
