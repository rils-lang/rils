use super::{Case, benchmark};

#[test]
fn host_call_scenarios_match_rust_for_scalars_strings_and_script_loop() {
    for case in [
        Case::Scalars,
        Case::Strings,
        Case::HostCallsScript,
        Case::VmInstanceCallLoop,
        Case::VmInstanceHandleLoop,
        Case::TypedScalars,
        Case::TypedStrings,
        Case::VmTypedFnLoop,
    ] {
        let bench = benchmark(25, case).expect("build host benchmark");
        bench.run().expect("run host benchmark");
    }
}
