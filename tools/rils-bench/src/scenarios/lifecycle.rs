use std::{collections::BTreeMap, fs, hint::black_box, path::Path, time::Instant};

use rils_bytecode::{BytecodeHost, BytecodeModule, compile, compile_with_host};
use rils_runtime::{ExecutionLimits, Value};

use super::{Benchmark, host as host_scenario, vm};

#[derive(Clone, Copy)]
pub(super) enum CompileCase {
    Small,
    Medium,
}

pub(super) fn compile_benchmark(work: usize, case: CompileCase) -> Result<Benchmark, String> {
    let (name, file) = match case {
        CompileCase::Small => ("compile-small", "vm_empty_call.rils"),
        CompileCase::Medium => ("compile-medium", "compile_medium.rils"),
    };
    let source = vm::read_case(file)?;
    let initial = compile(&source)
        .map_err(|error| error.to_string())?
        .to_bytes()
        .map_err(|error| error.to_string())?;
    let image_bytes = initial.len();
    black_box(initial);

    Ok(Benchmark {
        name,
        case: file.into(),
        integer_type: None,
        float_type: None,
        image_bytes: Some(image_bytes),
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            for _ in 0..work {
                let module = compile(&source).map_err(|error| error.to_string())?;
                let bytes = module.to_bytes().map_err(|error| error.to_string())?;
                black_box(bytes);
            }
            Ok(())
        }),
    })
}

pub(super) fn link_host(work: usize) -> Result<Benchmark, String> {
    let (contract, host) = host_scenario::bench_host()?;
    let source = vm::read_case("vm_host_calls.rils")?;
    let module = compile_with_host(&source, &contract).map_err(|error| error.to_string())?;
    let bytes = module.to_bytes().map_err(|error| error.to_string())?;
    let loaded = BytecodeModule::from_bytes(&bytes).map_err(|error| error.to_string())?;
    loaded
        .validate_host(&host)
        .map_err(|error| error.to_string())?;

    Ok(Benchmark {
        name: "link-host",
        case: "vm_host_calls.rils".into(),
        integer_type: None,
        float_type: None,
        image_bytes: Some(bytes.len()),
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            for _ in 0..work {
                loaded
                    .validate_host(&host)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        }),
    })
}

pub(super) fn write_cold_start_image(path: &Path) -> Result<usize, String> {
    let source = vm::read_case("compile_medium.rils")?;
    let module = compile(&source).map_err(|error| error.to_string())?;
    let bytes = module.to_bytes().map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create `{}`: {error}", parent.display()))?;
    }
    fs::write(path, &bytes)
        .map_err(|error| format!("failed to write `{}`: {error}", path.display()))?;
    Ok(bytes.len())
}

pub(super) fn cold_start_probe(
    work: usize,
    image_file: Option<&Path>,
) -> Result<Benchmark, String> {
    let (bytes, case_label) = match image_file {
        Some(path) => {
            let bytes = fs::read(path)
                .map_err(|error| format!("failed to read image `{}`: {error}", path.display()))?;
            (bytes, format!("cold-image:{}", path.display()))
        }
        None => {
            let source = vm::read_case("compile_medium.rils")?;
            let module = compile(&source).map_err(|error| error.to_string())?;
            let bytes = module.to_bytes().map_err(|error| error.to_string())?;
            (bytes, "compile_medium.rils".to_owned())
        }
    };
    let image_bytes = bytes.len();
    let count = i32::try_from(work).map_err(|_| "cold-start-probe work exceeds i32")?;
    let limits = ExecutionLimits::new(work.max(1).saturating_mul(2_048).max(100_000), 1024);

    Ok(Benchmark {
        name: "cold-start-probe",
        case: case_label,
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: Some(image_bytes),
        storage: None,
        phase_runner: Some(Box::new(move || {
            let mut phases = BTreeMap::new();

            let t0 = Instant::now();
            let host = BytecodeHost::standard();
            phases.insert("init_host_ns".to_owned(), t0.elapsed().as_nanos());

            let t1 = Instant::now();
            let module = BytecodeModule::from_bytes(&bytes).map_err(|error| error.to_string())?;
            phases.insert("decode_verify_ns".to_owned(), t1.elapsed().as_nanos());

            let t2 = Instant::now();
            module
                .validate_host(&host)
                .map_err(|error| error.to_string())?;
            phases.insert("link_host_ns".to_owned(), t2.elapsed().as_nanos());

            let t3 = Instant::now();
            let result = module
                .call_value_with_host_and_limits(
                    "run",
                    vec![Value::from(rils_runtime::value::native_i32(count))],
                    &host,
                    limits,
                )
                .map_err(|error| error.to_string())?;
            phases.insert("execute_ns".to_owned(), t3.elapsed().as_nanos());
            black_box(result);

            Ok(phases)
        })),
        run: Box::new(|| Ok(())),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/lifecycle.rs"]
mod tests;
