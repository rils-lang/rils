//! An inline array of empty collection headers exposes fixed per-container costs.
use std::{hint::black_box, rc::Rc};

use rils_stdlib::{Type, storage::Contiguous};
use rils_value::{DynamicLayout, DynamicValue};

use super::{Benchmark, StorageMetrics};
use crate::metrics::{begin_measurement, finish_measurement};

pub(super) fn benchmark(work: usize) -> Result<Benchmark, String> {
    if work == 0 {
        return Err("header count must be positive".into());
    }
    let item = DynamicLayout::sequence::<Contiguous>(
        Type::named("BenchmarkEmptySequence"),
        DynamicLayout::copy_of::<i32>(Type::I32),
    );
    let array = DynamicLayout::array(item.clone(), work)?;
    drop(build(&array, &item, work)?);
    let measure = begin_measurement();
    let prepared = build(&array, &item, work)?;
    let retained = finish_measurement(measure);
    for index in 0..work {
        if prepared.view().field(index)?.sequence_len()? != 0 {
            return Err("header workload contains a nonempty sequence".into());
        }
    }
    let storage = StorageMetrics {
        element_stride_bytes: (work > 1).then_some(item.layout().size()),
        element_span_bytes: array.layout().size(),
        retained_heap_bytes: retained
            .allocated_bytes
            .saturating_sub(retained.deallocated_bytes),
        header_bytes: item.layout().size(),
    };
    Ok(Benchmark {
        name: "sequence-empty-headers",
        case: "native-empty-sequence-array".into(),
        integer_type: None,
        float_type: None,
        image_bytes: None,
        storage: Some(storage),
        phase_runner: None,
        run: Box::new(move || {
            black_box(build(&array, &item, work)?);
            Ok(())
        }),
    })
}

fn build(
    array: &Rc<DynamicLayout>,
    item: &Rc<DynamicLayout>,
    work: usize,
) -> Result<DynamicValue, String> {
    let values = (0..work)
        .map(|_| DynamicValue::sequence(item.clone(), vec![]))
        .collect::<Result<Vec<_>, _>>()?;
    DynamicValue::record(array.clone(), values)
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/headers.rs"]
mod tests;
