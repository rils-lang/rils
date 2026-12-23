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

    let conflicting = r#"
        struct Pair { a: usize, b: string }
        fn overwrite_pair(whole: &mut Pair, field: &mut usize) -> usize {
            *whole = Pair { a: 2usize, b: "y".to_string() };
            *field
        }
        fn run() -> usize {
            let mut p = Pair { a: 1usize, b: "x".to_string() };
            let whole = &mut p;
            let field = &mut p.a;
            overwrite_pair(whole, field)
        }
        run()
    "#;
    for err in [
        compile(conflicting)
            .err()
            .expect("conflicting borrow must fail")
            .to_string(),
        rils_runtime::eval_value(conflicting)
            .unwrap_err()
            .to_string(),
    ] {
        assert!(
            err.contains("borrow") || err.contains("referenced"),
            "expected borrow rejection, got: {err}"
        );
    }

    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();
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

    let move_blocked = r#"
        fn move_blocked_while_in_vec() -> string {
            let mut s = "live".to_string();
            let mut refs: Vec<&mut string> = Vec::new();
            refs.push(&mut s);
            let moved = s;
            let _ = refs.len();
            moved
        }
        move_blocked_while_in_vec()
    "#;
    for move_err in [
        compile(move_blocked)
            .err()
            .expect("move while borrowed must fail")
            .to_string(),
        rils_runtime::eval_value(move_blocked)
            .unwrap_err()
            .to_string(),
    ] {
        assert!(
            move_err.contains("borrowed") || move_err.contains("referenced"),
            "expected move rejection while in Vec, got: {move_err}"
        );
    }

    let escape_source = r#"
        fn escape_vec_of_local_ref() -> Vec<&mut i32> {
            let mut local = 9;
            let mut refs: Vec<&mut i32> = Vec::new();
            refs.push(&mut local);
            refs
        }
        escape_vec_of_local_ref()
    "#;
    for escape_err in [
        compile(escape_source)
            .err()
            .expect("local-ref escape must fail")
            .to_string(),
        rils_runtime::eval_value(escape_source)
            .unwrap_err()
            .to_string(),
    ] {
        assert!(
            escape_err.contains("escape")
                || escape_err.contains("local")
                || escape_err.contains("reference"),
            "expected local-ref escape rejection, got: {escape_err}"
        );
    }

    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();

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
