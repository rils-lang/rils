use super::*;

#[test]
fn repeated_reads_and_writes_cover_inline_and_spilled_projection_paths() {
    for storage in [ProjectionStorage::Array, ProjectionStorage::Sequence] {
        for depth in [0, 1, 3, 4, 8, 32] {
            for work in [1, 17] {
                for write in [false, true] {
                    let benchmark = benchmark(work, depth, storage, write).unwrap();
                    for _ in 0..3 {
                        benchmark.run().unwrap();
                    }
                }
            }
        }
    }
    assert!(benchmark(0, 0, ProjectionStorage::Array, false).is_err());
    assert!(benchmark(1, 33, ProjectionStorage::Sequence, true).is_err());
}
