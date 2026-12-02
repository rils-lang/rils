use std::hint::black_box;

use rils_bytecode::BytecodeHost;
use rils_runtime::{ExecutionLimits, Value};

use crate::metrics::{begin_measurement, finish_measurement};

use super::{Benchmark, StorageMetrics, vm};

const MAX_TREE_DEPTH: usize = 16;

pub(super) fn benchmark(work: usize) -> Result<Benchmark, String> {
    if work == 0 || work > MAX_TREE_DEPTH {
        return Err(format!(
            "vm-recursive-tree --work (depth) must be in 1..={MAX_TREE_DEPTH}, got {work}"
        ));
    }
    let depth = work as i32;
    let source = vm::read_case("vm_recursive_tree.rils")?;
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let node_count = (1_usize << (work + 1)) - 1;
    let limits = ExecutionLimits::new(node_count.saturating_mul(256).max(100_000), 1024);

    // Warm descriptor caches once before measuring retained resident tree heap bytes.
    drop(
        module
            .call_value_with_host_and_limits(
                "build_tree",
                vec![
                    Value::from(rils_runtime::value::native_i32(depth)),
                    Value::from(rils_runtime::value::native_i32(1)),
                ],
                &host,
                limits,
            )
            .map_err(|error| error.to_string())?,
    );

    let measure = begin_measurement();
    let resident_tree = module
        .call_value_with_host_and_limits(
            "build_tree",
            vec![
                Value::from(rils_runtime::value::native_i32(depth)),
                Value::from(rils_runtime::value::native_i32(1)),
            ],
            &host,
            limits,
        )
        .map_err(|error| error.to_string())?;
    let retained = finish_measurement(measure);
    black_box(&resident_tree);
    let retained_heap_bytes = retained
        .allocated_bytes
        .saturating_sub(retained.deallocated_bytes);
    drop(resident_tree);

    let storage = StorageMetrics {
        element_stride_bytes: None,
        element_span_bytes: node_count,
        retained_heap_bytes,
        header_bytes: std::mem::size_of::<Value>(),
    };

    let expected = expected_sum(depth, 1);
    let argument = Value::from(rils_runtime::value::native_i32(depth));
    let expected_value = Value::from(rils_runtime::value::native_i32(expected));
    vm::verify_result(
        &module,
        &host,
        "build_and_sum",
        limits,
        argument.clone(),
        expected_value.clone(),
    )?;

    Ok(Benchmark {
        name: "vm-recursive-tree",
        case: "vm_recursive_tree.rils".into(),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: Some(storage),
        phase_runner: None,
        run: Box::new(move || {
            vm::verify_result(
                &module,
                &host,
                "build_and_sum",
                limits,
                argument.clone(),
                expected_value.clone(),
            )
        }),
    })
}

fn expected_sum(depth: i32, seed: i32) -> i32 {
    if depth <= 0 {
        return (seed % 97) + 1;
    }
    expected_sum(depth - 1, seed * 2 + 1) + expected_sum(depth - 1, seed * 2 + 2)
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/tree.rs"]
mod tests;
