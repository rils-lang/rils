use rils_bytecode::{BytecodeHost, BytecodeModule, compile};
use rils_execution::{
    ExecutionLimits, Value,
    value::{native_bool, native_i32},
};
use rils_runtime::Engine;

#[test]
fn linked_bytecode_instances_isolate_statics_and_support_repeated_execute_and_handles() {
    let source = include_str!("fixtures/vm_instance/stateful.rils");
    let compiled = compile(source).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let host = BytecodeHost::standard();

    for module in [compiled, loaded] {
        let linked = module.link(&host).unwrap();
        let tick = linked.function_handle("tick").unwrap();
        let read = linked.function_handle("read_counter").unwrap();

        let mut vm_a = linked.instantiate().unwrap();
        let mut vm_b = linked.instantiate().unwrap();

        assert_eq!(vm_a.execute().unwrap().get_cloned::<i32>(), Ok(15));
        assert_eq!(
            vm_a.call_handle(tick, vec![native_i32(3).into()])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(18)
        );
        // Repeated execute resets ephemeral top-level bindings without duplicating module slots
        // while keeping declared `static mut` state intact on this instance.
        assert_eq!(vm_a.execute().unwrap().get_cloned::<i32>(), Ok(23));
        assert_eq!(
            vm_a.call_handle(read, vec![]).unwrap().get_cloned::<i32>(),
            Ok(23)
        );

        // Second instance has completely isolated static storage.
        assert_eq!(
            vm_b.call("read_counter", vec![])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(10)
        );
        assert_eq!(
            vm_b.call_handle(tick, vec![native_i32(2).into()])
                .unwrap()
                .get_cloned::<i32>(),
            Ok(12)
        );
        assert_eq!(
            vm_a.call_handle(read, vec![]).unwrap().get_cloned::<i32>(),
            Ok(23)
        );
    }
}

#[test]
fn function_handles_reject_unknown_entry_and_cross_module_misuse() {
    let stateful = compile(include_str!("fixtures/vm_instance/stateful.rils"))
        .unwrap()
        .link_standard()
        .unwrap();
    let other = compile(include_str!("fixtures/vm_instance/other.rils"))
        .unwrap()
        .link_standard()
        .unwrap();

    assert!(stateful.function_handle("missing").is_err());

    let other_tick = other.function_handle("tick").unwrap();
    let mut vm_stateful = stateful.instantiate().unwrap();
    let err = vm_stateful
        .call_handle(other_tick, vec![native_i32(4).into()])
        .unwrap_err();
    assert!(
        err.message.contains("different linked bytecode module"),
        "{err}"
    );
}

#[test]
fn vm_instance_recovers_cleanly_after_runtime_and_reentrant_callback_errors() {
    let linked = compile(include_str!("fixtures/vm_instance/stateful.rils"))
        .unwrap()
        .link_standard()
        .unwrap();
    let mut vm = linked.instantiate().unwrap();
    let divide = vm.function_handle("divide").unwrap();
    let tick = vm.function_handle("tick").unwrap();

    assert!(
        vm.call_handle(divide, vec![native_i32(10).into(), native_i32(0).into()])
            .is_err()
    );
    // Instance remains healthy and usable after error unwind.
    assert_eq!(
        vm.call_handle(tick, vec![native_i32(4).into()])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(14)
    );

    let reentrant = compile(include_str!("fixtures/vm_instance/reentrant.rils"))
        .unwrap()
        .link_standard()
        .unwrap();
    let mut rvm = reentrant.instantiate().unwrap();
    let failing = rvm.function_handle("failing_callback").unwrap();

    assert!(
        rvm.call_handle(failing, vec![native_bool(true).into()])
            .is_err()
    );
    assert_eq!(
        rvm.call_handle(failing, vec![native_bool(false).into()])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(42)
    );
}

#[test]
fn same_vm_reentrant_callbacks_enforce_shared_depth_and_step_limits_and_match_interpreter() {
    let source = include_str!("fixtures/vm_instance/reentrant.rils");
    let interpreted = Engine::new()
        .eval_value(source)
        .unwrap()
        .get_cloned::<i32>()
        .unwrap();

    let linked = compile(source).unwrap().link_standard().unwrap();
    let mut vm = linked.instantiate().unwrap();
    assert_eq!(vm.execute().unwrap().get_cloned::<i32>(), Ok(interpreted));

    // Re-entrant Hash/PartialEq/Ord trait callbacks on HashMap & BTreeMap match expected sum (32 * 3 = 96).
    let trait_collections = vm.function_handle("trait_collections").unwrap();
    assert_eq!(
        vm.call_handle(trait_collections, vec![native_i32(32).into()])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(96)
    );

    // Combined Script -> Option::map -> Script recursion enforces shared max_call_depth.
    let nested = vm.function_handle("nested_callback_depth").unwrap();
    vm.set_limits(ExecutionLimits::new(100_000, 6));
    let depth_err = vm
        .call_handle(nested, vec![native_i32(10).into()])
        .unwrap_err();
    assert!(
        depth_err
            .message
            .contains("call stack exceeded the 6 frame limit"),
        "{depth_err}"
    );

    // Combined re-entrant execution enforces shared max_steps and resets cleanly on next call.
    vm.set_limits(ExecutionLimits::new(15, 64));
    let step_err = vm
        .call_handle(nested, vec![native_i32(8).into()])
        .unwrap_err();
    assert!(step_err.message.contains("step limit"), "{step_err}");

    vm.set_limits(ExecutionLimits::default());
    assert_eq!(
        vm.call_handle(nested, vec![native_i32(5).into()])
            .unwrap()
            .get_cloned::<i32>(),
        Ok(6)
    );
}

#[test]
fn vm_instance_supports_default_construction_and_trait_method_dispatch() {
    let linked = compile(include_str!("fixtures/vm_instance/reentrant.rils"))
        .unwrap()
        .link_standard()
        .unwrap();
    let mut vm = linked.instantiate().unwrap();
    let mut key: Value = vm.construct_default_value("Key").unwrap();
    let bumped = vm
        .call_trait_method("Key", "Bump", "bump", &mut key, vec![native_i32(5).into()])
        .unwrap()
        .get_cloned::<i32>();
    assert_eq!(bumped, Ok(12));
    let bumped_again = vm
        .call_trait_method("Key", "Bump", "bump", &mut key, vec![native_i32(8).into()])
        .unwrap()
        .get_cloned::<i32>();
    assert_eq!(bumped_again, Ok(20));
}
