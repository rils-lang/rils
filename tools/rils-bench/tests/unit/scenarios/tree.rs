use super::benchmark;

#[test]
fn recursive_tree_measures_retained_storage_and_matches_sum() {
    let bench = benchmark(5).expect("build recursive tree benchmark");
    assert!(
        bench
            .storage
            .as_ref()
            .is_some_and(|storage| storage.retained_heap_bytes > 0)
    );
    bench.run().expect("run recursive tree benchmark");
    assert!(benchmark(0).is_err());
    assert!(benchmark(17).is_err());
}
