//! Run a checked workload through a persistent public Engine.
use std::{cell::RefCell, fs, hint::black_box, path::PathBuf};

use rils_runtime::{Engine, ExecutionLimits};

use super::Benchmark;

pub(super) fn benchmark(
    name: &'static str,
    case: &'static str,
    work: i32,
    expected: i32,
) -> Result<Benchmark, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("cases")
        .join(case);
    let source =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut engine = Engine::new();
    engine.set_execution_limits(ExecutionLimits::new(
        (work as usize).max(1).saturating_mul(8 * 1024),
        ExecutionLimits::default().max_call_depth,
    ));
    engine
        .eval_value(&source)
        .map_err(|error| error.to_string())?;
    let engine = RefCell::new(engine);
    let invocation = format!("run({work})");
    let run = move || {
        let value = engine
            .borrow_mut()
            .eval_value(&invocation)
            .map_err(|error| error.to_string())?;
        let actual = value.get_cloned::<i32>()?;
        if actual != expected {
            return Err(format!("expected {expected}, received {actual}"));
        }
        black_box(value);
        Ok(())
    };
    run()?;
    Ok(Benchmark {
        name,
        case: case.into(),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(run),
    })
}
