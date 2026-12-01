//! Complete VM iterator calls, with source construction documented in each case.
use super::{Benchmark, vm::benchmark_case};
use crate::args::{IteratorCall, IteratorSource, SplitOperation};
use rils_runtime::{
    Value,
    value::{native_i32, native_usize},
};

pub(super) fn string_split(work: usize, operation: SplitOperation) -> Result<Benchmark, String> {
    let (function, per_round) = match operation {
        SplitOperation::Create => ("create", 0),
        SplitOperation::ForCount => ("for_count", 5),
        SplitOperation::NextCount => ("next_count", 5),
        SplitOperation::ForLen => ("for_len", 26),
        SplitOperation::NextLen => ("next_len", 26),
    };
    let rounds = i32::try_from(work).map_err(|_| "rounds exceed i32")?;
    let expected = work
        .checked_mul(per_round)
        .ok_or("split checksum exceeds usize")?;
    let mut benchmark = benchmark_case(
        "string_split.rils",
        function,
        work,
        native_i32(rounds).into(),
        native_usize(expected).into(),
        "vm-string-split",
        None,
    )?;
    benchmark.case = format!("string_split.rils::{function}");
    Ok(benchmark)
}

pub(super) fn benchmark(
    work: usize,
    source: IteratorSource,
    call: IteratorCall,
) -> Result<Benchmark, String> {
    build(work, source, call, false)
}

pub(super) fn interpreter_benchmark(
    work: usize,
    source: IteratorSource,
    call: IteratorCall,
) -> Result<Benchmark, String> {
    build(work, source, call, true)
}

fn build(
    work: usize,
    source: IteratorSource,
    call: IteratorCall,
    interpreter: bool,
) -> Result<Benchmark, String> {
    use IteratorCall::{For, Next};
    use IteratorSource::{
        BorrowedArray, BorrowedMap, BorrowedVec, Generator, OwnedVec, Range, Script,
    };
    let case = match (source, call) {
        (OwnedVec, Next) => "vm_iterator_owned_vec_next.rils",
        (OwnedVec, For) => "vm_iterator_owned_vec_for.rils",
        (BorrowedVec, Next) => "vm_iterator_borrowed_vec_next.rils",
        (BorrowedVec, For) => "vm_iterator_borrowed_vec_for.rils",
        (BorrowedMap, Next) => "vm_iterator_borrowed_map_next.rils",
        (BorrowedMap, For) => "vm_iterator_borrowed_map_for.rils",
        (BorrowedArray, Next) => "vm_iterator_borrowed_array_next.rils",
        (BorrowedArray, For) => "vm_iterator_borrowed_array_for.rils",
        (Generator, Next) => "vm_iterator_generator_next.rils",
        (Generator, For) => "vm_iterator_generator_for.rils",
        (Range, Next) => "vm_iterator_range_next.rils",
        (Range, For) => "vm_iterator_range_for.rils",
        (Script, Next) => "vm_iterator_script_next.rils",
        (Script, For) => "vm_iterator_script_for.rils",
    };
    let count = i32::try_from(work).map_err(|_| "work does not fit in i32")?;
    let expected = count
        .checked_mul(36)
        .ok_or("iterator checksum exceeds i32")?;
    if interpreter {
        return super::interpreter::benchmark("ast-iterator-next", case, count, expected);
    }
    // The existing VM budget is per work item; each round advances eight items.
    benchmark_case(
        case,
        "run",
        work.max(1).saturating_mul(8),
        Value::from(native_i32(count)),
        Value::from(native_i32(expected)),
        "vm-iterator-next",
        Some("i32"),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/iterator.rs"]
mod tests;
