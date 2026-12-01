use rils_bytecode::BytecodeHost;
use rils_runtime::{ExecutionLimits, Value};

use super::{Benchmark, vm};

const MAX_FIB_WORK: usize = 35;
const MAX_DEEP_RECURSION_WORK: usize = 2_048;

pub(super) fn fib_recursive(work: usize) -> Result<Benchmark, String> {
    if work == 0 || work > MAX_FIB_WORK {
        return Err(format!(
            "vm-fib-recursive --work must be in 1..={MAX_FIB_WORK}, got {work}"
        ));
    }
    let n = work as i32;
    let expected = fib_expected(n);
    let source = vm::read_case("vm_recursion.rils")?;
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let calls = 2_usize.saturating_pow(work as u32);
    let limits = ExecutionLimits::new(calls.saturating_mul(32).max(100_000), 1024);
    let argument = Value::from(rils_runtime::value::native_i32(n));
    let expected_value = Value::from(rils_runtime::value::native_i32(expected));
    vm::verify_result(
        &module,
        &host,
        "fib",
        limits,
        argument.clone(),
        expected_value.clone(),
    )?;

    Ok(Benchmark {
        name: "vm-fib-recursive",
        case: "vm_recursion.rils".into(),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            vm::verify_result(
                &module,
                &host,
                "fib",
                limits,
                argument.clone(),
                expected_value.clone(),
            )
        }),
    })
}

pub(super) fn deep_recursion(work: usize) -> Result<Benchmark, String> {
    if work == 0 || work > MAX_DEEP_RECURSION_WORK {
        return Err(format!(
            "vm-deep-recursion --work must be in 1..={MAX_DEEP_RECURSION_WORK}, got {work}"
        ));
    }
    let depth = work as i32;
    let expected = deep_expected(depth);
    let source = vm::read_case("vm_recursion.rils")?;
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let limits = ExecutionLimits::new(
        work.saturating_mul(4_096).max(100_000),
        work.saturating_add(32).max(1024),
    );
    let argument = Value::from(rils_runtime::value::native_i32(depth));
    let expected_value = Value::from(rils_runtime::value::native_i32(expected));
    vm::verify_result(
        &module,
        &host,
        "deep_recursion",
        limits,
        argument.clone(),
        expected_value.clone(),
    )?;

    Ok(Benchmark {
        name: "vm-deep-recursion",
        case: "vm_recursion.rils".into(),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            vm::verify_result(
                &module,
                &host,
                "deep_recursion",
                limits,
                argument.clone(),
                expected_value.clone(),
            )
        }),
    })
}

fn fib_expected(n: i32) -> i32 {
    let (mut a, mut b) = (0_i32, 1_i32);
    for _ in 0..n {
        let next = a + b;
        a = b;
        b = next;
    }
    a
}

fn descend_expected(depth: i32, seed: i32) -> i32 {
    let a = seed + 1;
    let b = (a * 3) % 10_007;
    if depth <= 0 {
        return b;
    }
    (descend_expected(depth - 1, b) + a) % 1_000_003
}

fn deep_expected(depth: i32) -> i32 {
    let mut acc = 1_i32;
    for i in 0..16 {
        acc = (acc + descend_expected(depth, i)) % 1_000_003;
    }
    acc
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/recursion.rs"]
mod tests;
