use super::{IntegerType, empty_call, integer_loop};
use clap::ValueEnum;

#[test]
fn empty_call_returns_its_argument() {
    empty_call(1_000)
        .expect("build empty VM call")
        .run()
        .expect("run empty VM call");
}

#[test]
fn integer_loop_returns_the_expected_sum() {
    integer_loop(1_000)
        .expect("build VM integer loop")
        .run()
        .expect("run VM integer loop");
}

#[test]
fn modular_loop_matches_rust_for_empty_and_repeated_execution() {
    for work in [0, 1, 10_000] {
        let benchmark = super::modular_loop(work).expect("build VM modular loop");
        benchmark.run().expect("run VM modular loop");
        benchmark.run().expect("repeat VM modular loop");
    }
    assert!(super::modular_loop(i32::MAX as usize + 1).is_err());
}

#[test]
fn counter_loop_supports_each_benchmarked_integer_type() {
    for &integer_type in IntegerType::value_variants() {
        super::counter_loop(100, integer_type)
            .expect("build VM counter loop")
            .run()
            .expect("run VM counter loop");
        for mixed in [false, true] {
            super::family_loop(1_000, integer_type, mixed)
                .unwrap()
                .run()
                .unwrap();
        }
    }
    assert!(super::counter_loop(128, IntegerType::I8).is_err());
}
