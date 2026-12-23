use rils_bytecode::BytecodeHost;
use rils_runtime::Value;

use crate::args::FloatType;

use super::{Benchmark, vm};

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Loop,
    Dot,
}

pub(super) fn benchmark(
    work: usize,
    float_type: FloatType,
    operation: Operation,
) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "float benchmark work exceeds i32")?;
    let source = vm::read_case("vm_float.rils.in")?.replace("FLOAT", float_type.name());
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let limits = vm::execution_limits(work);
    let (function, name) = match operation {
        Operation::Loop => ("float_loop", "vm-float-loop"),
        Operation::Dot => ("float_dot", "vm-float-dot"),
    };
    let argument = Value::from(rils_runtime::value::native_i32(count));
    let expected = expected_value(count, float_type, operation);
    vm::verify_result(
        &module,
        &host,
        function,
        limits,
        argument.clone(),
        expected.clone(),
    )?;

    Ok(Benchmark {
        name,
        case: "vm_float.rils.in".into(),
        integer_type: None,
        float_type: Some(float_type.name()),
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
                expected.clone(),
            )
        }),
    })
}

fn expected_value(count: i32, float_type: FloatType, operation: Operation) -> Value {
    match (float_type, operation) {
        (FloatType::F32, Operation::Loop) => {
            let mut x = 1.0_f32;
            let mut acc = 0.0_f32;
            for _ in 0..count {
                x = x * 0.75_f32 + 0.5_f32;
                if x > 1.9_f32 {
                    x -= 1.0_f32;
                }
                acc = acc + x * 0.25_f32 - 0.125_f32;
            }
            rils_runtime::value::native_f32(acc).into()
        }
        (FloatType::F64, Operation::Loop) => {
            let mut x = 1.0_f64;
            let mut acc = 0.0_f64;
            for _ in 0..count {
                x = x * 0.75_f64 + 0.5_f64;
                if x > 1.9_f64 {
                    x -= 1.0_f64;
                }
                acc = acc + x * 0.25_f64 - 0.125_f64;
            }
            rils_runtime::value::native_f64(acc).into()
        }
        (FloatType::F32, Operation::Dot) => {
            let (mut ax, mut ay, mut az, mut aw) = (0.25_f32, 0.5_f32, 0.75_f32, 1.0_f32);
            let (bx, by, bz, bw) = (1.125_f32, 0.875_f32, 0.625_f32, 0.375_f32);
            let mut sum = 0.0_f32;
            for _ in 0..count {
                let dot = ax * bx + ay * by + az * bz + aw * bw;
                sum += dot * 0.0625_f32;
                ax += 0.125_f32;
                if ax > 2.0_f32 {
                    ax -= 1.5_f32;
                }
                ay += 0.0625_f32;
                if ay > 2.0_f32 {
                    ay -= 1.5_f32;
                }
                az += 0.03125_f32;
                if az > 2.0_f32 {
                    az -= 1.5_f32;
                }
                aw += 0.015625_f32;
                if aw > 2.0_f32 {
                    aw -= 1.5_f32;
                }
            }
            rils_runtime::value::native_f32(sum).into()
        }
        (FloatType::F64, Operation::Dot) => {
            let (mut ax, mut ay, mut az, mut aw) = (0.25_f64, 0.5_f64, 0.75_f64, 1.0_f64);
            let (bx, by, bz, bw) = (1.125_f64, 0.875_f64, 0.625_f64, 0.375_f64);
            let mut sum = 0.0_f64;
            for _ in 0..count {
                let dot = ax * bx + ay * by + az * bz + aw * bw;
                sum += dot * 0.0625_f64;
                ax += 0.125_f64;
                if ax > 2.0_f64 {
                    ax -= 1.5_f64;
                }
                ay += 0.0625_f64;
                if ay > 2.0_f64 {
                    ay -= 1.5_f64;
                }
                az += 0.03125_f64;
                if az > 2.0_f64 {
                    az -= 1.5_f64;
                }
                aw += 0.015625_f64;
                if aw > 2.0_f64 {
                    aw -= 1.5_f64;
                }
            }
            rils_runtime::value::native_f64(sum).into()
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/float.rs"]
mod tests;
