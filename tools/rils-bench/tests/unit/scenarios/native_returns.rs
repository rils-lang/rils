use super::{Case, benchmark};

#[test]
fn native_return_workloads_validate_empty_and_repeated_calls() {
    for case in [Case::Number, Case::String, Case::Iterator] {
        for work in [0, 1, 17] {
            benchmark(work, case).unwrap().run().unwrap();
        }
    }
}
