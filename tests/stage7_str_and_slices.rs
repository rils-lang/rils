use rils::{
    BytecodeHost, BytecodeModule, FunctionSignature, HostContract, RefStr, Type, compile,
    compile_with_host, eval_value,
};

#[test]
fn stage7_str_and_slice_semantics_match_interpreter_vm_and_loaded_bytecode() {
    for (name, source) in [
        (
            "static &str and literals",
            include_str!("fixtures/stage7_str_and_slices/static_str_and_literals.rils"),
        ),
        (
            "str methods and zero-copy cursors",
            include_str!("fixtures/stage7_str_and_slices/str_methods_and_cursors.rils"),
        ),
        (
            "owned string, format!, and coercions",
            include_str!("fixtures/stage7_str_and_slices/owned_string_and_format.rils"),
        ),
        (
            "slices and zero-alloc KeyRef lookups",
            include_str!("fixtures/stage7_str_and_slices/slices_and_key_ref.rils"),
        ),
        (
            "zero-copy slice subslicing and convenience methods",
            include_str!("fixtures/stage7_str_and_slices/slice_subslicing.rils"),
        ),
    ] {
        let interpreted = eval_value(source)
            .unwrap_or_else(|error| panic!("interpreter rejected {name}: {error}"));
        let compiled =
            compile(source).unwrap_or_else(|error| panic!("compiler rejected {name}: {error}"));
        let bytes = compiled.to_bytes().unwrap();
        let loaded = BytecodeModule::from_bytes(&bytes).unwrap();
        let vm_value = compiled
            .execute_value()
            .unwrap_or_else(|error| panic!("VM rejected {name}: {error}"));
        let loaded_value = loaded
            .execute_value()
            .unwrap_or_else(|error| panic!("loaded VM rejected {name}: {error}"));
        for (backend, value) in [
            ("interpreter", interpreted),
            ("vm", vm_value),
            ("loaded", loaded_value),
        ] {
            assert_eq!(value.get_cloned::<bool>(), Ok(true), "{name} ({backend})");
        }
    }
}

#[test]
fn stage7_str_rules_reject_invalid_programs_across_frontend_interpreter_and_compiler() {
    for (name, source) in [
        (
            "local &str return escape",
            include_str!("fixtures/stage7_str_and_slices/reject_local_str_return.rils"),
        ),
        (
            "local &str closure capture",
            include_str!("fixtures/stage7_str_and_slices/reject_local_str_closure.rils"),
        ),
        (
            "bare unsized str parameter",
            include_str!("fixtures/stage7_str_and_slices/reject_bare_str_param.rils"),
        ),
        (
            "mutable &mut str reference",
            include_str!("fixtures/stage7_str_and_slices/reject_mut_str_ref.rils"),
        ),
        (
            "direct &str struct field",
            include_str!("fixtures/stage7_str_and_slices/reject_struct_str_ref_field.rils"),
        ),
        (
            "deref of unsized &str",
            include_str!("fixtures/stage7_str_and_slices/reject_deref_str.rils"),
        ),
        (
            "mutating string while &str borrow is live",
            include_str!("fixtures/stage7_str_and_slices/reject_mutate_while_str_borrowed.rils"),
        ),
        (
            "bare unsized slice range index value",
            include_str!("fixtures/stage7_str_and_slices/reject_bare_slice_range_index.rils"),
        ),
        (
            "local sub-slice return escape",
            include_str!("fixtures/stage7_str_and_slices/reject_subslice_escape.rils"),
        ),
        (
            "mutating Vec while sub-slice borrow is live",
            include_str!("fixtures/stage7_str_and_slices/reject_mutate_while_subslice_live.rils"),
        ),
        (
            "mutable sub-slice from immutable binding",
            include_str!("fixtures/stage7_str_and_slices/reject_mut_subslice_from_immutable.rils"),
        ),
    ] {
        assert!(
            compile(source).is_err(),
            "compiler unexpectedly accepted {name}"
        );
        assert!(
            eval_value(source).is_err(),
            "interpreter unexpectedly accepted {name}"
        );
    }
}

#[test]
fn stage7_typed_host_and_manifest_round_trip_str_ref() {
    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "host::tag",
            FunctionSignature::fixed(vec![Type::str_ref()], Type::String),
            "host::str",
        )
        .unwrap();

    // Verify HostContract JSON & binary manifest round-trip with `&str` parameter.
    let json = contract.to_manifest_json().unwrap();
    let from_json = HostContract::from_manifest_json(&json).unwrap();
    assert_eq!(from_json, contract);
    let bin = contract.to_manifest_bytes().unwrap();
    let from_bin = HostContract::from_manifest_bytes(&bin).unwrap();
    assert_eq!(from_bin, contract);

    let mut host = BytecodeHost::standard();
    host.allow_capability("host::str");
    host.register_typed("host::tag", "host::str", |s: RefStr| format!("[{}]", s.0))
        .unwrap();

    let source = include_str!("fixtures/stage7_str_and_slices/typed_host_str.rils");
    let compiled = compile_with_host(source, &contract).unwrap();
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();

    for module in [&compiled, &loaded] {
        let linked = module.link(&host).unwrap();
        let mut vm = linked.instantiate().unwrap();
        let measure = linked.typed_fn::<(&str,), usize>("measure_str").unwrap();
        let echo = linked.typed_fn::<(bool,), RefStr>("echo_static").unwrap();
        let call_host = linked.typed_fn::<(&str,), String>("call_host_str").unwrap();

        assert_eq!(measure.call(&mut vm, ("  héllo  ",)).unwrap(), 6);
        assert_eq!(echo.call(&mut vm, (true,)).unwrap().0, "yes");
        assert_eq!(echo.call(&mut vm, (false,)).unwrap().0, "no");
        assert_eq!(call_host.call(&mut vm, ("  rils  ",)).unwrap(), "[rils]");
    }
}

#[test]
fn slice_subslicing_runtime_bounds_and_frontend_diagnostics() {
    for (name, source) in [
        (
            "inverted Vec range",
            "fn run() -> usize { let v = vec![1, 2, 3]; let s = &v[3..1]; s.len() } run()",
        ),
        (
            "out-of-bounds Vec range",
            "fn run() -> usize { let v = vec![1, 2, 3]; let s = &v[0..4]; s.len() } run()",
        ),
        (
            "out-of-bounds array range",
            "fn run() -> usize { let a = [1, 2, 3]; let s = &a[1..5]; s.len() } run()",
        ),
        (
            "out-of-bounds index on Vec sub-slice",
            "fn run() -> i32 { let v = vec![1, 2, 3, 4]; let s = &v[1..3]; s[2] } run()",
        ),
        (
            "out-of-bounds index on array sub-slice",
            "fn run() -> i32 { let a = [1, 2, 3, 4]; let s = &a[1..3]; s[2] } run()",
        ),
        (
            "out-of-bounds split_at",
            "fn run() -> usize { let v = vec![1, 2]; let (a, _) = v.split_at(3); a.len() } run()",
        ),
    ] {
        assert!(
            eval_value(source).is_err(),
            "interpreter unexpectedly succeeded on {name}"
        );
        let compiled = compile(source).unwrap_or_else(|error| {
            panic!("expected runtime failure (compile ok) for {name}: {error}")
        });
        let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
        assert!(
            compiled.execute_value().is_err(),
            "VM unexpectedly succeeded on {name}"
        );
        assert!(
            loaded.execute_value().is_err(),
            "loaded VM unexpectedly succeeded on {name}"
        );
    }

    let valid = rils::analysis::analyze(include_str!(
        "fixtures/stage7_str_and_slices/slice_subslicing.rils"
    ))
    .unwrap();
    assert!(
        valid.diagnostics.is_empty(),
        "unexpected analyzer diagnostics on valid slice_subslicing fixture: {:?}",
        valid.diagnostics
    );

    let bare = rils::analysis::analyze(include_str!(
        "fixtures/stage7_str_and_slices/reject_bare_slice_range_index.rils"
    ))
    .unwrap();
    assert!(
        !bare.diagnostics.is_empty(),
        "expected analyzer diagnostic for bare unsized slice index"
    );
}
