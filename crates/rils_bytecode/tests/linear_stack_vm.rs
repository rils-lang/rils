use rils_bytecode::{BytecodeModule, compile};
use rils_execution::value::native_i32;

fn assert_parity_i64(source: &str, expected: i64) {
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let interpreted = rils_runtime::eval_value(source).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<i64>(), Ok(expected), "{backend}");
    }
}

fn assert_parity_i32(source: &str, expected: i32) {
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let interpreted = rils_runtime::eval_value(source).unwrap();
    for (backend, value) in [
        ("interpreter", interpreted),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<i32>(), Ok(expected), "{backend}");
    }
}

#[test]
fn linear_stack_slab_growth_preserves_caller_frame_references() {
    let source = include_str!("fixtures/linear_stack_vm/slab_growth_refs.rils");
    let expected = rils_runtime::eval_value(source)
        .unwrap()
        .get_cloned::<i64>()
        .unwrap();
    assert_parity_i64(source, expected);
}

#[test]
fn sibling_field_borrows_allow_disjoint_mutation_and_reject_whole_overwrite() {
    let source = include_str!("fixtures/linear_stack_vm/sibling_field_borrows.rils");
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", rils_runtime::eval_value(source).unwrap()),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<usize>(), Ok(28usize), "{backend}");
    }

    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();
    let err = vm
        .call("overwrite_while_field_borrowed", vec![])
        .unwrap_err();
    assert!(
        err.message.contains("referenced"),
        "expected borrow rejection, got: {err}"
    );
    // Instance remains clean and usable after borrow error unwind.
    assert_eq!(
        vm.call("sibling_mutation_works", vec![])
            .unwrap()
            .get_cloned::<usize>(),
        Ok(28usize)
    );
}

#[test]
fn mixed_copy_partial_move_and_enum_wildcard_destructure_drop_accurately() {
    let source = include_str!("fixtures/linear_stack_vm/partial_move_and_enum_drop.rils");
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    for (backend, value) in [
        ("interpreter", rils_runtime::eval_value(source).unwrap()),
        ("VM", compiled.execute_value().unwrap()),
        ("loaded VM", loaded.execute_value().unwrap()),
    ] {
        assert_eq!(value.get_cloned::<bool>(), Ok(true), "{backend}");
    }
}

#[test]
fn loop_closures_allocate_independent_capture_cells_per_iteration() {
    let source = include_str!("fixtures/linear_stack_vm/loop_capture_cells.rils");
    assert_parity_i32(source, 216);
}

#[test]
fn external_ref_bridge_supports_vec_writeback_and_enforces_borrow_and_escape_rules() {
    let source = include_str!("fixtures/linear_stack_vm/external_ref_vec_bridge.rils");
    assert_parity_i32(source, 100);

    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();

    let move_err = vm.call("move_blocked_while_in_vec", vec![]).unwrap_err();
    assert!(
        move_err.message.contains("referenced"),
        "expected move rejection while in Vec, got: {move_err}"
    );

    let escape_err = vm.call("escape_vec_of_local_ref", vec![]).unwrap_err();
    assert!(
        escape_err.message.contains("escape")
            || escape_err.message.contains("local")
            || escape_err.message.contains("reference"),
        "expected local-ref escape rejection, got: {escape_err}"
    );

    assert_eq!(
        vm.call("vec_mut_refs_write_back", vec![])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(100)
    );
}

#[test]
fn error_unwinding_releases_all_borrow_headers_and_keeps_vm_reusable() {
    let source = include_str!("fixtures/linear_stack_vm/unwind_borrow_recovery.rils");
    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();

    assert_eq!(vm.execute().unwrap().get_cloned::<i32>(), Ok(42));
    assert!(vm.call("failing_with_active_borrows", vec![]).is_err());
    assert!(vm.call("failing_callback_with_borrows", vec![]).is_err());
    assert_eq!(
        vm.call("healthy", vec![native_i32(5).into()])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(35)
    );
}
