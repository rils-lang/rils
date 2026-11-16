use super::{IteratorCall, IteratorSource, benchmark, interpreter_benchmark};

#[test]
fn iterator_sources_and_calls_agree_on_empty_and_repeated_checksums() {
    for source in [
        IteratorSource::OwnedVec,
        IteratorSource::BorrowedVec,
        IteratorSource::BorrowedMap,
        IteratorSource::BorrowedArray,
        IteratorSource::Generator,
        IteratorSource::Range,
        IteratorSource::Script,
    ] {
        for call in [IteratorCall::Next, IteratorCall::For] {
            for work in [0, 1, 3] {
                for run in [benchmark, interpreter_benchmark] {
                    run(work, source, call)
                        .unwrap_or_else(|error| panic!("{source:?}/{call:?}/{work}: {error}"))
                        .run()
                        .unwrap();
                }
            }
        }
    }
}

#[test]
fn iterator_checksum_overflow_is_rejected_before_compilation() {
    assert!(
        benchmark(
            i32::MAX as usize,
            IteratorSource::OwnedVec,
            IteratorCall::Next,
        )
        .is_err()
    );
}
