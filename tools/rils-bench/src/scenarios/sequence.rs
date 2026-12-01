//! Native storage workloads separate retained bytes from temporary call allocations.
use super::Benchmark;
use crate::metrics::{begin_measurement, finish_measurement};
use rils_stdlib::{
    Type,
    storage::{Contiguous, SequenceMutation},
};
use rils_value::{DynamicLayout, DynamicValue};
use std::{hint::black_box, rc::Rc};

#[derive(Clone, Copy)]
pub(super) enum Operation {
    Build,
    Index,
    Mutate,
    IntoIter,
}

pub(crate) struct StorageMetrics {
    pub(crate) element_stride_bytes: Option<usize>,
    pub(crate) element_span_bytes: usize,
    pub(crate) retained_heap_bytes: u64,
    pub(crate) header_bytes: usize,
}
impl StorageMetrics {
    pub(crate) fn json(&self) -> String {
        let stride = self
            .element_stride_bytes
            .map_or_else(|| "null".into(), |n| n.to_string());
        format!(
            "{{\"element_stride_bytes\":{stride},\"element_span_bytes\":{},\"retained_heap_bytes\":{},\"header_bytes\":{}}}",
            self.element_span_bytes, self.retained_heap_bytes, self.header_bytes
        )
    }
}

pub(super) fn benchmark(work: usize, operation: Operation) -> Result<Benchmark, String> {
    if work == 0 || work > i32::MAX as usize {
        return Err("sequence work must be in 1..=i32::MAX".into());
    }
    let item = DynamicLayout::copy_of::<i32>(Type::I32);
    let layout =
        DynamicLayout::sequence::<Contiguous>(Type::named("BenchmarkSequence"), item.clone());
    // Warm descriptor caches before measuring the retained storage independently.
    drop(build(&layout, &item, work)?);
    let measure = begin_measurement();
    let prepared = build(&layout, &item, work)?;
    let retained = finish_measurement(measure);
    let storage = measure_storage(
        &prepared,
        retained
            .allocated_bytes
            .saturating_sub(retained.deallocated_bytes),
    )?;
    let name = match operation {
        Operation::Build => "sequence-build",
        Operation::Index => "sequence-index",
        Operation::Mutate => "sequence-mutate",
        Operation::IntoIter => "sequence-into-iter",
    };
    Ok(Benchmark {
        name,
        case: "native-sequence-i32".into(),
        integer_type: Some("i32"),
        image_bytes: None,
        storage: Some(storage),
        run: Box::new(move || {
            if matches!(operation, Operation::Index) {
                let mut sum = 0i64;
                for index in 0..work {
                    sum += prepared.with_sequence_item(index, |value| {
                        value.with_rust::<i32, _>(|n| i64::from(*n))
                    })??;
                }
                return verify_sum(sum, work);
            }
            let mut value = build(&layout, &item, work)?;
            match operation {
                Operation::Build => {
                    black_box(&value);
                }
                Operation::Mutate => {
                    // Bound the number of O(n) shifts while keeping their size repeatable.
                    for _ in 0..64 {
                        let index = work / 2;
                        value.insert_sequence_item(
                            index,
                            DynamicValue::from_rust(item.clone(), -1i32)?,
                        )?;
                        let removed = value
                            .take_sequence_item(index)?
                            .into_rust::<i32>()
                            .map_err(|e| e.1)?;
                        if removed != -1 {
                            return Err("sequence mutation changed element order".into());
                        }
                    }
                    if value.sequence_len()? != work {
                        return Err("sequence mutation changed length".into());
                    }
                }
                Operation::IntoIter => {
                    let mut sum = 0i64;
                    for value in value.drain_sequence()? {
                        sum += i64::from(value?.into_rust::<i32>().map_err(|e| e.1)?);
                    }
                    verify_sum(sum, work)?;
                }
                Operation::Index => unreachable!(),
            }
            Ok(())
        }),
    })
}

fn build(
    layout: &Rc<DynamicLayout>,
    item: &Rc<DynamicLayout>,
    work: usize,
) -> Result<DynamicValue, String> {
    let mut value = DynamicValue::sequence(layout.clone(), vec![])?;
    for n in 0..work {
        value.push_sequence_item(DynamicValue::from_rust(item.clone(), n as i32)?)?;
    }
    Ok(value)
}

fn verify_sum(sum: i64, work: usize) -> Result<(), String> {
    let expected = (work as i64) * (work as i64 - 1) / 2;
    if black_box(sum) == expected {
        Ok(())
    } else {
        Err(format!("sequence sum {sum} differs from {expected}"))
    }
}

fn measure_storage(
    value: &DynamicValue,
    retained_heap_bytes: u64,
) -> Result<StorageMetrics, String> {
    let length = value.sequence_len()?;
    let address = |index| {
        value
            .with_sequence_item(index, |value| {
                value.with_rust::<i32, _>(|n| n as *const i32 as usize)
            })
            .and_then(|v| v)
    };
    let first = address(0)?;
    let last = address(length - 1)?;
    let span = last
        .checked_sub(first)
        .and_then(|n| n.checked_add(4))
        .ok_or("sequence storage is not ordered by address")?;
    let stride = if length > 1 {
        address(1)?.checked_sub(first)
    } else {
        None
    };
    if let Some(stride) = stride {
        for index in 0..length {
            if address(index)? != first + index * stride {
                return Err("sequence element spacing is not uniform".into());
            }
        }
    }
    Ok(StorageMetrics {
        element_stride_bytes: stride,
        element_span_bytes: span,
        retained_heap_bytes,
        header_bytes: value.descriptor().layout().size(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/sequence.rs"]
mod tests;
