use std::{fs, hint::black_box, path::PathBuf};

use rils_bytecode::{BytecodeHost, BytecodeModule};
use rils_runtime::{ExecutionLimits, Value};

use crate::args::IntegerType;

use super::Benchmark;

pub(super) fn empty_call(work: usize) -> Result<Benchmark, String> {
    let value = i32::try_from(work).map_err(|_| "work does not fit in i32".to_owned())?;
    benchmark_case(
        "vm_empty_call.rils",
        "echo",
        work,
        Value::from(rils_runtime::value::native_i32(value)),
        Value::from(rils_runtime::value::native_i32(value)),
        "vm-empty-call",
        Some("i32"),
    )
}

pub(super) fn counter_loop(work: usize, integer_type: IntegerType) -> Result<Benchmark, String> {
    let expected = integer_type.value(work)?;
    benchmark_case(
        "vm_counter.rils.in",
        "count_to",
        work,
        expected.clone(),
        expected,
        "vm-counter-loop",
        Some(integer_type.name()),
    )
}

pub(super) fn integer_loop(work: usize) -> Result<Benchmark, String> {
    let work = i64::try_from(work).map_err(|_| "work exceeds i64::MAX".to_owned())?;
    let expected = work
        .checked_mul(work.saturating_sub(1))
        .and_then(|value| value.checked_div(2))
        .ok_or_else(|| "work produces an i64 overflow".to_owned())?;
    benchmark_case(
        "vm_integer_loop.rils",
        "sum_to",
        usize::try_from(work).unwrap_or(usize::MAX),
        Value::from(rils_runtime::value::native_i64(work)),
        Value::from(rils_runtime::value::native_i64(expected)),
        "vm-integer-loop",
        Some("i64"),
    )
}

pub(super) fn family_loop(
    work: usize,
    integer: IntegerType,
    mixed: bool,
) -> Result<Benchmark, String> {
    let expected = (0..work).fold(1usize, |x, _| (x * 3 + 1) % 37);
    benchmark_case(
        "vm_integer_family.rils.in",
        if mixed { "mixed" } else { "arithmetic" },
        work,
        rils_runtime::value::native_usize(work).into(),
        integer.value(expected)?,
        if mixed {
            "vm-mixed-family-loop"
        } else {
            "vm-family-loop"
        },
        Some(integer.name()),
    )
}

pub(super) fn modular_loop(work: usize) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "work does not fit in i32".to_owned())?;
    let expected = (0..count).fold(1_i32, |x, _| (x * 17 + 11) % 1_000_003);
    benchmark_case(
        "vm_modular_loop.rils",
        "run",
        work,
        Value::from(rils_runtime::value::native_i32(count)),
        Value::from(rils_runtime::value::native_i32(expected)),
        "vm-modular-loop",
        Some("i32"),
    )
}

pub(super) fn hash_map_counts(work: usize) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "work exceeds i32")?;
    let remainder = i64::from(count % 100);
    let checksum = i64::from(count / 100) * 4950 + remainder * (remainder - 1) / 2;
    let expected = i32::try_from(checksum).map_err(|_| "weighted key count exceeds i32")?;
    benchmark_case(
        "vm_hash_map_counts.rils",
        "count_keys",
        work,
        rils_runtime::value::native_i32(count).into(),
        rils_runtime::value::native_i32(expected).into(),
        "vm-hash-map-counts",
        Some("i32"),
    )
}

pub(super) fn vec_push(
    work: usize,
    function: &'static str,
    name: &'static str,
) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "work exceeds i32")?;
    benchmark_case(
        "vm_vec_push.rils",
        function,
        work,
        rils_runtime::value::native_i32(count).into(),
        rils_runtime::value::native_usize(work).into(),
        name,
        None,
    )
}

pub(super) fn variant_probe(
    work: usize,
    function: &'static str,
    name: &'static str,
) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "work exceeds i32")?;
    let count = Value::from(rils_runtime::value::native_i32(count));
    benchmark_case(
        "variant_probe.rils",
        function,
        work,
        count.clone(),
        count,
        name,
        Some("i32"),
    )
}

pub(super) fn benchmark_case(
    case_name: &'static str,
    function: &'static str,
    work: usize,
    argument: Value,
    expected: Value,
    name: &'static str,
    integer_type: Option<&'static str>,
) -> Result<Benchmark, String> {
    let mut source = read_case(case_name)?;
    if case_name.ends_with(".rils.in") {
        source = source.replace(
            "INTEGER",
            integer_type.ok_or("missing benchmark integer type")?,
        );
    }
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let limits = execution_limits(work);
    verify_result(
        &module,
        &host,
        function,
        limits,
        argument.clone(),
        expected.clone(),
    )?;

    Ok(Benchmark {
        name,
        case: case_name.into(),
        integer_type,
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            verify_result(
                &module,
                &host,
                function,
                limits,
                argument.clone(),
                expected.clone(),
            )
        }),
    })
}

pub(super) fn benchmark_image(
    case: &'static str,
    work: usize,
    name: &'static str,
    stripped: bool,
    load: bool,
) -> Result<Benchmark, String> {
    let module = rils_bytecode::compile(&read_case(case)?).map_err(|e| e.to_string())?;
    let bytes = if stripped {
        module.to_stripped_bytes()
    } else {
        module.to_bytes()
    }
    .map_err(|e| e.to_string())?;
    let module = BytecodeModule::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let count = i32::try_from(work).map_err(|_| "work exceeds i32".to_owned())?;
    let value = Value::from(rils_runtime::value::native_i32(count));
    let host = BytecodeHost::standard();
    let run = move || {
        verify_result(
            &module,
            &host,
            "run",
            execution_limits(work),
            value.clone(),
            value.clone(),
        )
    };
    run()?;
    Ok(Benchmark {
        name,
        case: case.into(),
        integer_type: None,
        float_type: None,
        image_bytes: Some(bytes.len()),
        storage: None,
        phase_runner: None,
        run: if load {
            Box::new(move || {
                black_box(BytecodeModule::from_bytes(&bytes).map_err(|e| e.to_string())?);
                Ok(())
            })
        } else {
            Box::new(run)
        },
    })
}

pub(super) fn verify_result(
    module: &BytecodeModule,
    host: &BytecodeHost,
    function: &str,
    limits: ExecutionLimits,
    argument: Value,
    expected: Value,
) -> Result<(), String> {
    let result = module
        .call_value_with_host_and_limits(function, vec![argument], host, limits)
        .map_err(|error| error.to_string())?;
    if result != expected {
        return Err(format!("expected {expected}, received {result}"));
    }
    black_box(result);
    Ok(())
}

pub(super) fn read_case(name: &str) -> Result<String, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("cases")
        .join(name);
    fs::read_to_string(&path)
        .map_err(|error| format!("failed to read `{}`: {error}", path.display()))
}

pub(super) fn execution_limits(work: usize) -> ExecutionLimits {
    ExecutionLimits::new(
        work.max(1).saturating_mul(256),
        ExecutionLimits::default().max_call_depth,
    )
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/vm.rs"]
mod tests;
