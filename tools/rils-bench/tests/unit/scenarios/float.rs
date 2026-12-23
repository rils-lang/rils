use super::{Operation, benchmark};
use crate::args::FloatType;

#[test]
fn float_loop_and_dot_match_rust_for_f32_and_f64() {
    for float_type in [FloatType::F32, FloatType::F64] {
        for operation in [Operation::Loop, Operation::Dot] {
            let bench = benchmark(128, float_type, operation).expect("build float benchmark");
            bench.run().expect("run float benchmark");
        }
    }
}
