use std::{cell::RefCell, hint::black_box};

use rils_bytecode::{BytecodeHost, HostContract, RefStr, compile_with_host};
use rils_execution::{
    FunctionSignature, Type,
    value::{native_i32, native_string, native_usize},
};
use rils_runtime::{ExecutionLimits, Value};

use super::{Benchmark, vm};

#[derive(Clone, Copy)]
pub(super) enum Case {
    Scalars,
    Strings,
    HostCallsScript,
    VmInstanceCallLoop,
    VmInstanceHandleLoop,
    TypedScalars,
    TypedStrings,
    VmTypedFnLoop,
}

const CAPABILITY: &str = "bench::host";

pub(super) fn bench_host() -> Result<(HostContract, BytecodeHost), String> {
    let mix_sig = FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32);
    let tag_sig = FunctionSignature::fixed(vec![Type::str_ref(), Type::I32], Type::String);

    let mut contract = HostContract::new();
    contract
        .register_function(1, "bench::mix_i32", mix_sig.clone(), CAPABILITY)
        .map_err(|error| error.to_string())?;
    contract
        .register_function(2, "bench::tag_string", tag_sig.clone(), CAPABILITY)
        .map_err(|error| error.to_string())?;

    let mut host = BytecodeHost::standard();
    host.allow_capability(CAPABILITY);
    host.register_function("bench::mix_i32", mix_sig, CAPABILITY, mix_i32_host)?;
    host.register_function("bench::tag_string", tag_sig, CAPABILITY, tag_string_host)?;
    Ok((contract, host))
}

fn bench_typed_host() -> Result<(HostContract, BytecodeHost), String> {
    let mix_sig = FunctionSignature::fixed(vec![Type::I32, Type::I32], Type::I32);
    let tag_sig = FunctionSignature::fixed(vec![Type::str_ref(), Type::I32], Type::String);

    let mut contract = HostContract::new();
    contract
        .register_function(1, "bench::mix_i32", mix_sig, CAPABILITY)
        .map_err(|error| error.to_string())?;
    contract
        .register_function(2, "bench::tag_string", tag_sig, CAPABILITY)
        .map_err(|error| error.to_string())?;

    let mut host = BytecodeHost::standard();
    host.allow_capability(CAPABILITY);
    host.register_typed("bench::mix_i32", CAPABILITY, mix_i32)?;
    host.register_typed(
        "bench::tag_string",
        CAPABILITY,
        |prefix: RefStr, id: i32| format!("{}:{id}", prefix.0),
    )?;
    Ok((contract, host))
}

fn mix_i32_host(arguments: &[Value]) -> Result<Value, String> {
    let a = arguments[0].get_cloned::<i32>()?;
    let b = arguments[1].get_cloned::<i32>()?;
    Ok(native_i32(mix_i32(a, b)).into())
}

fn tag_string_host(arguments: &[Value]) -> Result<Value, String> {
    let prefix = arguments[0].get_cloned::<String>()?;
    let id = arguments[1].get_cloned::<i32>()?;
    Ok(native_string(format!("{prefix}:{id}")).into())
}

fn mix_i32(a: i32, b: i32) -> i32 {
    (a.wrapping_mul(31) ^ b.wrapping_add(17)).rem_euclid(1_000_003)
}

pub(super) fn benchmark(work: usize, case: Case) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "host benchmark work exceeds i32")?;
    let (contract, host) = bench_host()?;
    let source = vm::read_case("vm_host_calls.rils")?;
    let module = compile_with_host(&source, &contract).map_err(|error| error.to_string())?;
    let limits = ExecutionLimits::new(work.max(1).saturating_mul(256).max(100_000), 1024);

    match case {
        Case::Scalars => {
            let expected = (0..count).fold(1_i32, mix_i32);
            let argument = Value::from(native_i32(count));
            let expected_value = Value::from(native_i32(expected));
            vm::verify_result(
                &module,
                &host,
                "call_scalars",
                limits,
                argument.clone(),
                expected_value.clone(),
            )?;
            Ok(Benchmark {
                name: "vm-host-call-scalars",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(move || {
                    vm::verify_result(
                        &module,
                        &host,
                        "call_scalars",
                        limits,
                        argument.clone(),
                        expected_value.clone(),
                    )
                }),
            })
        }
        Case::Strings => {
            let expected: usize = (0..count)
                .map(|i| {
                    let id = i % 1000;
                    // "item:" (5) + decimal digits of id
                    5 + if id < 10 {
                        1
                    } else if id < 100 {
                        2
                    } else {
                        3
                    }
                })
                .sum();
            let argument = Value::from(native_i32(count));
            let expected_value = Value::from(native_usize(expected));
            vm::verify_result(
                &module,
                &host,
                "call_strings",
                limits,
                argument.clone(),
                expected_value.clone(),
            )?;
            Ok(Benchmark {
                name: "vm-host-call-strings",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(move || {
                    vm::verify_result(
                        &module,
                        &host,
                        "call_strings",
                        limits,
                        argument.clone(),
                        expected_value.clone(),
                    )
                }),
            })
        }
        Case::HostCallsScript => {
            let expected = (0..count).fold(1_i32, |acc, _| (acc * 17 + 11) % 1_000_003);
            let run_once = move || {
                let mut acc = 1_i32;
                for _ in 0..count {
                    let result = module
                        .call_value_with_host_and_limits(
                            "step",
                            vec![Value::from(native_i32(acc))],
                            &host,
                            limits,
                        )
                        .map_err(|error| error.to_string())?;
                    acc = result.get_cloned::<i32>()?;
                }
                if acc != expected {
                    return Err(format!("expected {expected}, received {acc}"));
                }
                black_box(acc);
                Ok(())
            };
            run_once()?;
            Ok(Benchmark {
                name: "host-call-script-loop",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(run_once),
            })
        }
        Case::VmInstanceCallLoop | Case::VmInstanceHandleLoop => {
            let expected = (0..count).fold(1_i32, |acc, _| (acc * 17 + 11) % 1_000_003);
            let linked = module.link(&host).map_err(|error| error.to_string())?;
            let handle = linked
                .function_handle("step")
                .map_err(|error| error.to_string())?;
            let instance = RefCell::new(
                linked
                    .instantiate_with_limits(limits)
                    .map_err(|error| error.to_string())?,
            );
            let use_handle = matches!(case, Case::VmInstanceHandleLoop);
            let name = if use_handle {
                "vm-instance-handle-loop"
            } else {
                "vm-instance-call-loop"
            };
            let run_once = move || {
                let mut vm = instance.borrow_mut();
                let mut acc = 1_i32;
                for _ in 0..count {
                    let result = if use_handle {
                        vm.call_handle_value(handle, vec![Value::from(native_i32(acc))])
                    } else {
                        vm.call_value("step", vec![Value::from(native_i32(acc))])
                    }
                    .map_err(|error| error.to_string())?;
                    acc = result.get_cloned::<i32>()?;
                }
                if acc != expected {
                    return Err(format!("expected {expected}, received {acc}"));
                }
                black_box(acc);
                Ok(())
            };
            run_once()?;
            Ok(Benchmark {
                name,
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(run_once),
            })
        }
        Case::TypedScalars => {
            let (_typed_contract, typed_host) = bench_typed_host()?;
            let expected = (0..count).fold(1_i32, mix_i32);
            let linked = module
                .link(&typed_host)
                .map_err(|error| error.to_string())?;
            let call_scalars = linked
                .typed_fn::<(i32,), i32>("call_scalars")
                .map_err(|error| error.to_string())?;
            let instance = RefCell::new(
                linked
                    .instantiate_with_limits(limits)
                    .map_err(|error| error.to_string())?,
            );
            let run_once = move || {
                let mut vm = instance.borrow_mut();
                let result = call_scalars
                    .call(&mut vm, (count,))
                    .map_err(|error| error.to_string())?;
                if result != expected {
                    return Err(format!("expected {expected}, received {result}"));
                }
                black_box(result);
                Ok(())
            };
            run_once()?;
            Ok(Benchmark {
                name: "vm-typed-host-call-scalars",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(run_once),
            })
        }
        Case::TypedStrings => {
            let (_typed_contract, typed_host) = bench_typed_host()?;
            let expected: usize = (0..count)
                .map(|i| {
                    let id = i % 1000;
                    5 + if id < 10 {
                        1
                    } else if id < 100 {
                        2
                    } else {
                        3
                    }
                })
                .sum();
            let linked = module
                .link(&typed_host)
                .map_err(|error| error.to_string())?;
            let call_strings = linked
                .typed_fn::<(i32,), usize>("call_strings")
                .map_err(|error| error.to_string())?;
            let instance = RefCell::new(
                linked
                    .instantiate_with_limits(limits)
                    .map_err(|error| error.to_string())?,
            );
            let run_once = move || {
                let mut vm = instance.borrow_mut();
                let result = call_strings
                    .call(&mut vm, (count,))
                    .map_err(|error| error.to_string())?;
                if result != expected {
                    return Err(format!("expected {expected}, received {result}"));
                }
                black_box(result);
                Ok(())
            };
            run_once()?;
            Ok(Benchmark {
                name: "vm-typed-host-call-strings",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(run_once),
            })
        }
        Case::VmTypedFnLoop => {
            let expected = (0..count).fold(1_i32, |acc, _| (acc * 17 + 11) % 1_000_003);
            let linked = module.link(&host).map_err(|error| error.to_string())?;
            let step_fn = linked
                .typed_fn::<(i32,), i32>("step")
                .map_err(|error| error.to_string())?;
            let instance = RefCell::new(
                linked
                    .instantiate_with_limits(limits)
                    .map_err(|error| error.to_string())?,
            );
            let run_once = move || {
                let mut vm = instance.borrow_mut();
                let mut acc = 1_i32;
                for _ in 0..count {
                    acc = step_fn
                        .call(&mut vm, (acc,))
                        .map_err(|error| error.to_string())?;
                }
                if acc != expected {
                    return Err(format!("expected {expected}, received {acc}"));
                }
                black_box(acc);
                Ok(())
            };
            run_once()?;
            Ok(Benchmark {
                name: "vm-typed-fn-loop",
                case: "vm_host_calls.rils".into(),
                integer_type: Some("i32"),
                float_type: None,
                image_bytes: None,
                storage: None,
                phase_runner: None,
                run: Box::new(run_once),
            })
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/host.rs"]
mod tests;
