use std::{cell::Cell, ptr, rc::Rc};

use rils_bytecode::{
    BytecodeHost, BytecodeModule, HostContract, RawSlot, RawVmContext, compile, compile_with_host,
};
use rils_execution::{FunctionSignature, RilsValue, Type};

const CAP: &str = "test::typed";

fn build_contract_and_host(reentrant_fn_idx: Rc<Cell<u32>>) -> (HostContract, BytecodeHost) {
    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "host::scale",
            FunctionSignature::fixed(vec![Type::I32], Type::I32),
            CAP,
        )
        .unwrap();
    contract
        .register_function(
            2,
            "host::scale",
            FunctionSignature::fixed(vec![Type::F64], Type::F64),
            CAP,
        )
        .unwrap();
    contract
        .register_function(
            3,
            "host::join_tag",
            FunctionSignature::fixed(vec![Type::String, Type::I32], Type::String),
            CAP,
        )
        .unwrap();
    contract
        .register_function(
            4,
            "host::checked_div",
            FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32),
            CAP,
        )
        .unwrap();
    contract
        .register_function(
            5,
            "host::inc",
            FunctionSignature::fixed(vec![Type::I32], Type::I32),
            CAP,
        )
        .unwrap();
    contract
        .register_function(
            6,
            "host::raw_double_via_script",
            FunctionSignature::fixed(vec![Type::I32], Type::I32),
            CAP,
        )
        .unwrap();

    let mut host = BytecodeHost::standard();
    host.allow_capability(CAP);

    // Overloaded typed host functions under the same name
    host.register_typed("host::scale", CAP, |x: i32| x * 3)
        .unwrap();
    host.register_typed("host::scale", CAP, |x: f64| x * 2.5)
        .unwrap();
    host.register_typed("host::join_tag", CAP, |prefix: String, n: i32| {
        format!("{prefix}:{n}")
    })
    .unwrap();
    host.register_typed_fallible("host::checked_div", CAP, |a: i32, b: i32| {
        if b == 0 {
            Err("host division by zero".to_owned())
        } else {
            Ok(a / b)
        }
    })
    .unwrap();
    host.register_typed("host::inc", CAP, |x: i32| x + 1)
        .unwrap();
    host.register_raw_host_function(
        "host::raw_double_via_script",
        FunctionSignature::fixed(vec![Type::I32], Type::I32),
        CAP,
        move |ctx: &mut dyn RawVmContext, args: &[RawSlot], ret: RawSlot| {
            let x = unsafe { ptr::read(args[0].ptr.cast::<i32>()) };
            let mut arg_val = x;
            let call_args = [RawSlot {
                ptr: (&mut arg_val as *mut i32).cast::<u8>(),
                layout_id: args[0].layout_id,
                is_ref: false,
            }];
            let mut inner = 0i32;
            unsafe {
                ctx.call_fn_reentrant(
                    reentrant_fn_idx.get(),
                    &call_args,
                    (&mut inner as *mut i32).cast::<u8>(),
                    ret.layout_id,
                )?;
                ptr::write(ret.ptr.cast::<i32>(), inner * 2);
            }
            Ok(())
        },
    )
    .unwrap();

    (contract, host)
}

fn run_typed_matrix(module: &BytecodeModule, host: &BytecodeHost, helper_cell: &Cell<u32>) {
    let linked = module.link(host).expect("link typed module");
    let helper_handle = linked
        .function_handle("helper_add_ten")
        .expect("helper_add_ten must exist");
    helper_cell.set(helper_handle.raw_id());
    let mut vm1 = linked.instantiate().expect("instantiate vm1");
    let mut vm2 = linked.instantiate().expect("instantiate vm2");

    // 1. 0-arg + isolated static state across VmInstances
    let f_zero = linked.typed_fn::<(), i32>("zero_arg").unwrap();
    assert_eq!(f_zero.call(&mut vm1, ()).unwrap(), 1);
    assert_eq!(f_zero.call(&mut vm1, ()).unwrap(), 2);
    assert_eq!(f_zero.call(&mut vm2, ()).unwrap(), 1);

    // 2. 1-arg scalar loop
    let f_step = vm1.typed_fn::<(i32,), i32>("step").unwrap();
    let mut acc = 1i32;
    for _ in 0..50 {
        acc = f_step.call(&mut vm1, (acc,)).unwrap();
    }
    let expected = (0..50).fold(1i32, |a, _| (a * 17 + 11) % 1_000_003);
    assert_eq!(acc, expected);

    // 3. Multi-arg with &str + overloaded typed host functions
    let f_multi = vm1
        .typed_fn::<(i32, f64, bool, char, &str), String>("format_multi")
        .unwrap();
    assert_eq!(
        f_multi
            .call(&mut vm1, (7, 2.0, true, 'Z', "score"))
            .unwrap(),
        "score:21"
    );
    assert_eq!(
        f_multi.call(&mut vm1, (7, 2.0, false, 'Z', "raw")).unwrap(),
        "raw"
    );

    // 4. Captured parameter binding
    let f_cap = vm1
        .typed_fn::<(i32, i32), i32>("add_with_captured_param")
        .unwrap();
    assert_eq!(f_cap.call(&mut vm1, (30, 12)).unwrap(), 42);

    // 5. Option<T>
    let f_opt = vm1
        .typed_fn::<(Option<i32>,), Option<String>>("roundtrip_option")
        .unwrap();
    assert_eq!(
        f_opt.call(&mut vm1, (Some(9),)).unwrap(),
        Some("n:9".to_owned())
    );
    assert_eq!(f_opt.call(&mut vm1, (None,)).unwrap(), None);

    // 6. Result<T, E>
    let f_res = vm1
        .typed_fn::<(Result<i32, String>,), Result<i32, String>>("roundtrip_result")
        .unwrap();
    assert_eq!(f_res.call(&mut vm1, (Ok(20),)).unwrap(), Ok(10));
    assert_eq!(
        f_res.call(&mut vm1, (Err("bad".to_owned()),)).unwrap(),
        Err("bad!".to_owned())
    );

    // 7. Tuples
    let f_tup = vm1
        .typed_fn::<((i32, String), bool), (String, i32)>("roundtrip_tuple")
        .unwrap();
    assert_eq!(
        f_tup.call(&mut vm1, ((10, "hi".to_owned()), true)).unwrap(),
        ("hi".to_owned(), 30)
    );
    assert_eq!(
        f_tup
            .call(&mut vm1, ((10, "hi".to_owned()), false))
            .unwrap(),
        ("hi".to_owned(), 10)
    );

    // 8. Vec<i32> & Vec<String> zero-Value round-trip
    let f_vec = vm1
        .typed_fn::<(Vec<i32>,), Vec<i32>>("sum_and_double_vec")
        .unwrap();
    assert_eq!(
        f_vec.call(&mut vm1, (vec![1, 2, 3, 4],)).unwrap(),
        vec![3, 6, 9, 12]
    );
    let f_svec = vm1
        .typed_fn::<(Vec<String>,), Vec<String>>("echo_strings")
        .unwrap();
    assert_eq!(
        f_svec
            .call(&mut vm1, (vec!["a".into(), "b".into()],))
            .unwrap(),
        vec!["a:1".to_owned(), "b:1".to_owned()]
    );

    // 9. Mixed RilsValue wildcard + VmInstance::call_dynamic on script struct Point
    let f_make_pt = vm1.typed_fn::<(i32, i32), RilsValue>("make_point").unwrap();
    let pt = f_make_pt.call(&mut vm1, (10, 20)).unwrap();
    assert_eq!(pt.field(0).unwrap().get_cloned::<i32>(), Ok(10));
    assert_eq!(pt.field(1).unwrap().get_cloned::<i32>(), Ok(20));

    let f_shift_pt = vm1
        .typed_fn::<(RilsValue, i32), RilsValue>("shift_point")
        .unwrap();
    let shifted = f_shift_pt.call(&mut vm1, (pt, 5)).unwrap();
    assert_eq!(shifted.field(0).unwrap().get_cloned::<i32>(), Ok(15));
    assert_eq!(shifted.field(1).unwrap().get_cloned::<i32>(), Ok(20));

    let dyn_pt = vm1
        .call_dynamic(
            "shift_point",
            &[
                shifted,
                RilsValue::new(rils_execution::value::native_i32(7).into()),
            ],
        )
        .unwrap();
    assert_eq!(dyn_pt.field(0).unwrap().get_cloned::<i32>(), Ok(22));

    // 10. Fallible typed host error & clean VmInstance recovery
    let f_div = vm1
        .typed_fn::<(i32, i32), i32>("call_fallible_div")
        .unwrap();
    assert_eq!(f_div.call(&mut vm1, (10, 2)).unwrap(), 5);
    let err = f_div
        .call(&mut vm1, (10, 0))
        .expect_err("divide by zero must error");
    assert!(err.to_string().contains("host division by zero"), "{err}");
    // Instance remains completely healthy after error
    assert_eq!(f_div.call(&mut vm1, (18, 3)).unwrap(), 6);

    // 11. First-class typed host function value inside Option::map
    let f_hof = vm1
        .typed_fn::<(i32,), i32>("call_host_as_fn_value")
        .unwrap();
    assert_eq!(f_hof.call(&mut vm1, (41,)).unwrap(), 42);

    // 12. Low-level register_raw_host_function + re-entrant VM callback on same stack
    let f_raw = vm1.typed_fn::<(i32,), i32>("call_raw_reentrant").unwrap();
    // helper_add_ten(5) = 15, * 2 = 30
    assert_eq!(f_raw.call(&mut vm1, (5,)).unwrap(), 30);
}

#[test]
fn typed_host_api_works_across_compiled_loaded_and_stripped_modules() {
    let source = include_str!("fixtures/typed_host_api/typed_script.rils");
    let helper_cell = Rc::new(Cell::new(0u32));
    let (contract, host) = build_contract_and_host(Rc::clone(&helper_cell));
    let compiled = compile_with_host(source, &contract).expect("compile typed_script.rils");
    let loaded = BytecodeModule::from_bytes(&compiled.to_bytes().unwrap()).unwrap();
    let stripped = BytecodeModule::from_bytes(&compiled.to_stripped_bytes().unwrap()).unwrap();

    run_typed_matrix(&compiled, &host, &helper_cell);
    run_typed_matrix(&loaded, &host, &helper_cell);

    // Verify stripped bytecode (export table preserved, debug locals stripped)
    // runs TypedFn and raw re-entrant host calls cleanly.
    let linked_s = stripped.link(&host).unwrap();
    helper_cell.set(linked_s.function_handle("helper_add_ten").unwrap().raw_id());
    let mut vm_s = linked_s.instantiate().unwrap();
    let f_step = linked_s.typed_fn::<(i32,), i32>("step").unwrap();
    assert_eq!(f_step.call(&mut vm_s, (1,)).unwrap(), 28);
    let f_raw = linked_s
        .typed_fn::<(i32,), i32>("call_raw_reentrant")
        .unwrap();
    assert_eq!(f_raw.call(&mut vm_s, (5,)).unwrap(), 30);
}

#[test]
fn typed_fn_and_register_typed_reject_mismatches_and_cross_module_misuse() {
    let m1 = compile("pub fn add(a: i32, b: i32) -> i32 { a + b }").unwrap();
    let m2 = compile("pub fn add(a: i32, b: i32) -> i32 { a + b }").unwrap();
    let l1 = m1.link_standard().unwrap();
    let l2 = m2.link_standard().unwrap();
    let mut vm2 = l2.instantiate().unwrap();

    // Unknown function
    assert!(l1.typed_fn::<(i32, i32), i32>("missing").is_err());
    // Wrong arity
    assert!(l1.typed_fn::<(i32,), i32>("add").is_err());
    // Wrong parameter type
    assert!(l1.typed_fn::<(i64, i32), i32>("add").is_err());
    // Wrong return type
    assert!(l1.typed_fn::<(i32, i32), i64>("add").is_err());
    // Cross-module TypedFn misuse
    let f1 = l1.typed_fn::<(i32, i32), i32>("add").unwrap();
    let err = f1
        .call(&mut vm2, (1, 2))
        .expect_err("cross-module call must fail");
    assert!(
        err.to_string().contains("different linked bytecode"),
        "{err}"
    );

    // Duplicate typed host registration rejected
    let mut host = BytecodeHost::standard();
    host.register_typed("dup::fn", CAP, |x: i32| x).unwrap();
    let dup = host
        .register_typed("dup::fn", CAP, |x: i32| x + 1)
        .expect_err("duplicate signature must fail");
    assert!(dup.contains("already registered"), "{dup}");

    // Same name with different signature is allowed (overload)
    host.register_typed("dup::fn", CAP, |x: f64| x).unwrap();

    // Unauthorized capability rejected at link time
    let mut contract = HostContract::new();
    contract
        .register_function(
            1,
            "secret::ping",
            FunctionSignature::fixed(vec![], Type::I32),
            "secret::cap",
        )
        .unwrap();
    let m_cap = compile_with_host("pub fn go() -> i32 { secret::ping() }", &contract).unwrap();
    let mut unauth_host = BytecodeHost::standard();
    unauth_host
        .register_typed("secret::ping", "secret::cap", || 1i32)
        .unwrap();
    assert!(m_cap.link(&unauth_host).is_err());
    unauth_host.allow_capability("secret::cap");
    let linked_cap = m_cap.link(&unauth_host).unwrap();
    let mut vm_cap = linked_cap.instantiate().unwrap();
    let f_go = linked_cap.typed_fn::<(), i32>("go").unwrap();
    assert_eq!(f_go.call(&mut vm_cap, ()).unwrap(), 1);
}
