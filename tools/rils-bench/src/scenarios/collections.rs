use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use rils_bytecode::BytecodeHost;
use rils_runtime::{ExecutionLimits, Value};

use super::{Benchmark, vm};

#[derive(Clone, Copy)]
pub(super) enum Case {
    HashMapStrings,
    BTreeMapInts,
    BTreeMapStrings,
    BTreeSetInts,
    VecDequeOps,
    BinaryHeapOps,
}

pub(super) fn benchmark(work: usize, case: Case) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "collection benchmark work exceeds i32")?;
    let source = vm::read_case("vm_collections.rils")?;
    let module = rils_bytecode::compile(&source).map_err(|error| error.to_string())?;
    let host = BytecodeHost::standard();
    let limits = ExecutionLimits::new(work.max(1).saturating_mul(1_024), 1024);
    let (function, name, expected_value) = match case {
        Case::HashMapStrings => (
            "hash_map_strings",
            "vm-hash-map-strings",
            Value::from(rils_runtime::value::native_i32(expected_hash_map_strings(
                count,
            )?)),
        ),
        Case::BTreeMapInts => (
            "btree_map_ints",
            "vm-btree-map-ints",
            Value::from(rils_runtime::value::native_i32(expected_btree_map_ints(
                count,
            )?)),
        ),
        Case::BTreeMapStrings => (
            "btree_map_strings",
            "vm-btree-map-strings",
            Value::from(rils_runtime::value::native_i32(expected_btree_map_strings(
                count,
            )?)),
        ),
        Case::BTreeSetInts => (
            "btree_set_ints",
            "vm-btree-set-ints",
            Value::from(rils_runtime::value::native_usize(expected_btree_set_ints(
                count,
            ))),
        ),
        Case::VecDequeOps => (
            "vec_deque_ops",
            "vm-vec-deque",
            Value::from(rils_runtime::value::native_i32(expected_vec_deque(count))),
        ),
        Case::BinaryHeapOps => (
            "binary_heap_ops",
            "vm-binary-heap",
            Value::from(rils_runtime::value::native_i32(expected_binary_heap(count))),
        ),
    };
    let argument = Value::from(rils_runtime::value::native_i32(count));
    vm::verify_result(
        &module,
        &host,
        function,
        limits,
        argument.clone(),
        expected_value.clone(),
    )?;

    Ok(Benchmark {
        name,
        case: "vm_collections.rils".into(),
        integer_type: Some("i32"),
        float_type: None,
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
                expected_value.clone(),
            )
        }),
    })
}

fn expected_hash_map_strings(count: i32) -> Result<i32, String> {
    let mut counts = [0_i64; 32];
    for i in 0..count {
        counts[(i % 32) as usize] += 1;
    }
    let total: i64 = counts
        .iter()
        .enumerate()
        .map(|(slot, &n)| ((slot as i64) + 1) * n)
        .sum();
    i32::try_from(total).map_err(|_| "weighted string key count exceeds i32".into())
}

fn expected_btree_map_ints(count: i32) -> Result<i32, String> {
    let mut counts = BTreeMap::<i32, i64>::new();
    for i in 0..count {
        let key = (i * 19 + 7) % 64;
        *counts.entry(key).or_insert(0) += 1;
    }
    let total: i64 = counts
        .into_iter()
        .map(|(key, n)| (i64::from(key) + 1) * n)
        .sum();
    i32::try_from(total).map_err(|_| "weighted btree int count exceeds i32".into())
}

fn expected_btree_map_strings(count: i32) -> Result<i32, String> {
    let mut counts = [0_i64; 32];
    for i in 0..count {
        let slot = ((i * 7 + 3) % 32) as usize;
        counts[slot] += 1;
    }
    let total: i64 = counts
        .iter()
        .enumerate()
        .map(|(slot, &n)| ((slot as i64) + 1) * n)
        .sum();
    i32::try_from(total).map_err(|_| "weighted btree string count exceeds i32".into())
}

fn expected_btree_set_ints(count: i32) -> usize {
    let mut set = BTreeSet::new();
    let mut hits = 0_usize;
    for i in 0..count {
        let key = (i * 13 + 5) % 64;
        if set.contains(&key) {
            hits += 1;
            set.remove(&key);
        } else {
            set.insert(key);
        }
    }
    hits + set.len()
}

fn expected_vec_deque(count: i32) -> i32 {
    let mut deque = VecDeque::new();
    let mut acc = 0_i32;
    for i in 0..count {
        deque.push_back(i % 101);
        if deque.len() > 32 {
            let popped = deque.pop_front().unwrap_or(0);
            acc = (acc + popped) % 1_000_003;
        }
    }
    while let Some(popped) = deque.pop_front() {
        acc = (acc + popped) % 1_000_003;
    }
    acc
}

fn expected_binary_heap(count: i32) -> i32 {
    let mut heap = BinaryHeap::new();
    let mut acc = 0_i32;
    for i in 0..count {
        heap.push((i * 37 + 11) % 257);
        if heap.len() > 32 {
            let top = heap.pop().unwrap_or(0);
            acc = (acc + top) % 1_000_003;
        }
    }
    while let Some(top) = heap.pop() {
        acc = (acc + top) % 1_000_003;
    }
    acc
}

#[cfg(test)]
#[path = "../../tests/unit/scenarios/collections.rs"]
mod tests;
