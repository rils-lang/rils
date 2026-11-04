use super::*;

#[test]
fn empty_header_workloads_measure_inline_size_and_validate_empty_values() {
    for count in [1, 17] {
        let benchmark = benchmark(count).unwrap();
        let storage = benchmark.storage.as_ref().unwrap();
        assert_eq!(
            storage.element_span_bytes,
            count * std::mem::size_of::<Contiguous>()
        );
        benchmark.run().unwrap();
    }
    assert!(benchmark(0).is_err());
}
