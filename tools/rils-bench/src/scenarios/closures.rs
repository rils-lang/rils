use rils_bytecode::BytecodeHost;
use rils_runtime::{ExecutionLimits, Value};

use super::{Benchmark, vm};

#[derive(Clone, Copy)]
pub(super) enum Case {
    ClosureCapture,
    HofCallback,
    NativeCallback,
}

pub(super) fn benchmark(work: usize, case: Case) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "closure benchmark work exceeds i32")?;
    let source = vm::read_case("vm_closures.rils")?;
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let limits = ExecutionLimits::new(work.max(1).saturating_mul(512), 1024);
    let (function, name, expected) = match case {
        Case::ClosureCapture => (
            "closure_capture",
            "vm-closure-capture",
            expected_accumulator(count),
        ),
        Case::HofCallback => (
            "hof_callback",
            "vm-hof-callback",
            expected_accumulator(count),
        ),
        Case::NativeCallback => (
            "native_callback",
            "vm-native-callback",
            expected_native_callback(count),
        ),
    };
    let argument = Value::from(rils_runtime::value::native_i32(count));
    let expected_value = Value::from(rils_runtime::value::native_i32(expected));
    vm::verify_result(
        &module,
        &host,
        function,
        limits,
        argument.clone(),
        expected_value.clone(),
    )?;

    Ok(Benchmark {
        name,
        case: "vm_closures.rils".into(),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            vm::verify_result(
                &module,
                &host,
                function,
                limits,
                argument.clone(),
                expected_value.clone(),
            )
        }),
    })
}

fn expected_accumulator(count: i32) -> i32 {
    let mut total = 7_i32;
    let mut last = 0_i32;
    for i in 0..count {
        total = (total + (i % 97) + 1) % 1_000_003;
        last = total;
    }
    last
}

fn expected_native_callback(count: i32) -> i32 {
    let mut acc = 0_i32;
    for i in 0..count {
        let mapped = ((i % 251) * 5 + 3) % 1_000_003;
        acc = (acc + mapped) % 1_000_003;
    }
    acc
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/closures.rs"]
mod tests;
