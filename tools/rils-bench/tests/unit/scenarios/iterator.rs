use super::{IteratorCall, IteratorSource, benchmark, interpreter_benchmark};

#[test]
fn split_operations_agree_with_the_interpreter_on_empty_and_repeated_rounds() {
    use crate::args::SplitOperation::*;
    let mut engine = rils_runtime::Engine::new();
    engine
        .eval_value(include_str!("../../../cases/string_split.rils"))
        .unwrap();
    for (operation, function, per_round) in [
        (Create, "create", 0),
        (ForCount, "for_count", 5),
        (NextCount, "next_count", 5),
        (ForLen, "for_len", 26),
        (NextLen, "next_len", 26),
    ] {
        for work in [0, 3] {
            super::string_split(work, operation).unwrap().run().unwrap();
            let result = engine.eval_value(&format!("{function}({work})")).unwrap();
            assert_eq!(result.get_cloned::<usize>(), Ok(work * per_round));
        }
    }
}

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
