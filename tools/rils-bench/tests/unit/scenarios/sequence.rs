use super::*;

#[test]
fn native_sequence_workloads_validate_results_and_report_physical_storage() {
    for work in [1, 17] {
        for operation in [
            Operation::Build,
            Operation::Index,
            Operation::Mutate,
            Operation::IntoIter,
        ] {
            let benchmark = benchmark(work, operation).unwrap();
            let storage = benchmark.storage.as_ref().unwrap();
            assert_eq!(storage.element_span_bytes, work * 4);
            assert_eq!(storage.element_stride_bytes, (work > 1).then_some(4));
            benchmark.run().unwrap();
        }
    }
    assert!(benchmark(0, Operation::Build).is_err());
}
