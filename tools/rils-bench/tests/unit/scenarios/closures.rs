use super::{Case, benchmark};

#[test]
fn closure_hof_and_native_callback_scenarios_execute_cleanly() {
    for case in [
        Case::ClosureCapture,
        Case::HofCallback,
        Case::NativeCallback,
    ] {
        let bench = benchmark(200, case).expect("build closure benchmark");
        bench.run().expect("run closure benchmark");
    }
}
