//! Real native method calls with leaf, composed and lazy iterator outputs.
use rils_runtime::{Value, value::native_i32};

use super::{Benchmark, vm::benchmark_case};

#[derive(Clone, Copy)]
pub(super) enum Case {
    Number,
    String,
    Iterator,
}

pub(super) fn benchmark(work: usize, case: Case) -> Result<Benchmark, String> {
    let (source, name, factor) = match case {
        Case::Number => (
            "vm_native_number_returns.rils",
            "vm-native-number-returns",
            1,
        ),
        Case::String => (
            "vm_native_string_returns.rils",
            "vm-native-string-returns",
            1,
        ),
        Case::Iterator => (
            "vm_native_iterator_returns.rils",
            "vm-native-iterator-returns",
            3,
        ),
    };
    let count = i32::try_from(work).map_err(|_| "work does not fit in i32")?;
    let expected = count.checked_mul(factor).ok_or("result exceeds i32")?;
    benchmark_case(
        source,
        "run",
        work,
        Value::from(native_i32(count)),
        Value::from(native_i32(expected)),
        name,
        Some("i32"),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/native_returns.rs"]
mod tests;
