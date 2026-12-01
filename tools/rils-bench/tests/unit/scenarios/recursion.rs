use super::{deep_recursion, fib_recursive};

#[test]
fn recursive_benchmarks_match_rust_and_reject_oversized_work() {
    fib_recursive(10)
        .expect("build fib benchmark")
        .run()
        .expect("run fib benchmark");
    assert!(fib_recursive(36).is_err());

    deep_recursion(64)
        .expect("build deep recursion benchmark")
        .run()
        .expect("run deep recursion benchmark");
    assert!(deep_recursion(3_000).is_err());
}
