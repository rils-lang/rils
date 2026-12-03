use rils_bytecode::{BytecodeModule, compile};
use rils_execution::Value;

fn executions(name: &str, source: &str) -> [(&'static str, Result<Value, String>); 3] {
    let module = compile(source).unwrap_or_else(|error| panic!("{name} must compile: {error}"));
    let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
    [
        (
            "interpreter",
            rils_runtime::eval_value(source).map_err(|error| error.to_string()),
        ),
        (
            "VM",
            module.execute_value().map_err(|error| error.to_string()),
        ),
        (
            "loaded VM",
            loaded.execute_value().map_err(|error| error.to_string()),
        ),
    ]
}

#[test]
fn slot_aliases_and_recursive_layouts_agree_across_execution_backends() {
    for (name, source) in [
        (
            "independent mutable and shared projections",
            include_str!("fixtures/slot_projection/aliases.rils"),
        ),
        (
            "root record replacement remains visible",
            include_str!("fixtures/slot_projection/root_aliases.rils"),
        ),
        (
            "recursive slot layout",
            include_str!("fixtures/slot_projection/recursive.rils"),
        ),
        (
            "nested slot replacement after child scope ends",
            include_str!("fixtures/slot_projection/nested_slot_released.rils"),
        ),
    ] {
        for (backend, result) in executions(name, source) {
            let value = result.unwrap_or_else(|error| panic!("{backend}, {name}: {error}"));
            assert_eq!(value.get_cloned::<i32>(), Ok(42), "{backend}, {name}");
        }
    }
}

#[test]
fn slot_projection_leases_reject_invalid_operations_at_execution() {
    for (name, source, messages) in [
        (
            "root replacement with a live descendant",
            include_str!("fixtures/slot_projection/root_descendant.rils"),
            &["borrowed", "referenced", "BorrowedTarget"][..],
        ),
        (
            "nested parent replacement",
            include_str!("fixtures/native_references/parent_replacement.rils"),
            &["borrowed", "referenced", "BorrowedTarget"][..],
        ),
        (
            "nested slot parent replacement with a live child projection",
            include_str!("fixtures/slot_projection/nested_slot_parent.rils"),
            &["borrowed", "referenced", "BorrowedTarget"][..],
        ),
        (
            "root replacement with an iterator lease",
            include_str!("fixtures/slot_projection/iterator_lease.rils"),
            &["borrowed", "referenced", "BorrowedTarget", "iteration"][..],
        ),
    ] {
        let interp_err = rils_runtime::eval_value(source).unwrap_err().to_string();
        assert!(
            messages.iter().any(|message| interp_err.contains(message)),
            "interpreter, {name}: {interp_err}"
        );
        match compile(source) {
            Err(error) => {
                let error = error.to_string();
                assert!(
                    messages.iter().any(|message| error.contains(message)),
                    "compile, {name}: {error}"
                );
            }
            Ok(module) => {
                let loaded = BytecodeModule::from_bytes(&module.to_bytes().unwrap()).unwrap();
                for (backend, module) in [("VM", module), ("loaded VM", loaded)] {
                    let error = module.execute_value().unwrap_err().to_string();
                    assert!(
                        messages.iter().any(|message| error.contains(message)),
                        "{backend}, {name}: {error}"
                    );
                }
            }
        }
    }
}

#[test]
fn slot_copy_requirement_is_checked_before_execution() {
    let source = include_str!("fixtures/slot_projection/copy_failure.rils");
    let interpreted = rils_runtime::eval_value(source).unwrap_err().to_string();
    let compiled = compile(source)
        .err()
        .expect("non-Copy get must not compile")
        .to_string();
    for error in [interpreted, compiled] {
        assert!(error.contains("required trait `Copy`"), "{error}");
    }
}
