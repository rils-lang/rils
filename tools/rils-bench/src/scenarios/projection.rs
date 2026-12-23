//! Repeated borrowed projections; construction and destruction are outside samples.
use std::{cell::RefCell, hint::black_box};

use rils_stdlib::{Type, storage::Contiguous};
use rils_value::{DynamicLayout, DynamicPathStep, DynamicValue};

use super::Benchmark;
use crate::args::ProjectionStorage;

pub(super) fn benchmark(
    work: usize,
    depth: usize,
    storage: ProjectionStorage,
    write: bool,
) -> Result<Benchmark, String> {
    if work == 0 || work > i32::MAX as usize || depth > 32 {
        return Err("projection work must be in 1..=i32::MAX and depth in 0..=32".into());
    }
    let leaf = DynamicLayout::copy_of::<i32>(Type::I32);
    let mut item = leaf.clone();
    let mut layers = Vec::with_capacity(depth);
    for level in 0..depth {
        item = DynamicLayout::record(
            Type::named(format!("ProjectionLayer{level}")),
            vec![("value".into(), item)],
        )?;
        layers.push(item.clone());
    }
    let values = (0..work)
        .map(|n| {
            let mut value = DynamicValue::from_rust(leaf.clone(), (n + 1) as i32)?;
            for layout in &layers {
                value = DynamicValue::record(layout.clone(), vec![value])?;
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let value = match storage {
        ProjectionStorage::Array => {
            DynamicValue::record(DynamicLayout::array(item, work)?, values)?
        }
        ProjectionStorage::Sequence => DynamicValue::sequence(
            DynamicLayout::sequence::<Contiguous>(Type::named("ProjectionSequence"), item),
            values,
        )?,
    };
    let prepared = RefCell::new((value, 1i64));
    Ok(Benchmark {
        name: if write {
            "storage-projection-write"
        } else {
            "storage-projection-read"
        },
        case: format!("native-{}-i32-depth-{depth}", storage.name()),
        integer_type: Some("i32"),
        float_type: None,
        image_bytes: None,
        storage: None,
        phase_runner: None,
        run: Box::new(move || {
            let mut sum = 0i64;
            let expected = work as i64 * (work as i64 + 1) / 2;
            if write {
                let mut prepared = prepared.borrow_mut();
                let (value, sign) = &mut *prepared;
                for index in 0..work {
                    let step = match storage {
                        ProjectionStorage::Array => DynamicPathStep::Field(index),
                        ProjectionStorage::Sequence => DynamicPathStep::Index(index),
                    };
                    let mut view = value.view_mut().into_project(step)?;
                    for _ in 0..depth {
                        view = view.into_project(DynamicPathStep::Field(0))?;
                    }
                    sum += view.with_rust_mut::<i32, _>(|n| {
                        *n = -*n;
                        i64::from(*black_box(n))
                    })?;
                }
                *sign = -*sign;
                verify(sum, expected * *sign)
            } else {
                let prepared = prepared.borrow();
                for index in 0..work {
                    let mut view = match storage {
                        ProjectionStorage::Array => prepared.0.view().field(index)?,
                        ProjectionStorage::Sequence => prepared.0.view().sequence_item(index)?,
                    };
                    for _ in 0..depth {
                        view = view.field(0)?;
                    }
                    sum += view.with_rust::<i32, _>(|n| i64::from(*black_box(n)))?;
                }
                verify(sum, expected)
            }
        }),
    })
}

fn verify(sum: i64, expected: i64) -> Result<(), String> {
    if black_box(sum) == expected {
        Ok(())
    } else {
        Err(format!("projected sum {sum} differs from {expected}"))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/projection.rs"]
mod tests;
