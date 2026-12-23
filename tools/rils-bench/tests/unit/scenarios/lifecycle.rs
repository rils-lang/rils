use super::{CompileCase, cold_start_probe, compile_benchmark, link_host, write_cold_start_image};

#[test]
fn compile_link_and_cold_start_probe_scenarios_succeed() {
    for case in [CompileCase::Small, CompileCase::Medium] {
        let bench = compile_benchmark(1, case).expect("build compile benchmark");
        assert!(bench.image_bytes.is_some_and(|bytes| bytes > 0));
        bench.run().expect("run compile benchmark");
    }

    link_host(2)
        .expect("build link-host benchmark")
        .run()
        .expect("run link-host benchmark");

    let temp_dir =
        std::env::temp_dir().join(format!("rils-bench-cold-start-{}", std::process::id()));
    let image_path = temp_dir.join("probe.rilsbc");
    let size = write_cold_start_image(&image_path).expect("write cold-start image");
    assert!(size > 0);
    let probe = cold_start_probe(8, Some(&image_path)).expect("build cold-start probe");
    let phases = probe
        .run_sample()
        .expect("run cold-start probe")
        .expect("cold-start probe emits phases");
    for key in [
        "init_host_ns",
        "decode_verify_ns",
        "link_host_ns",
        "execute_ns",
    ] {
        assert!(phases.contains_key(key), "missing phase {key}");
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
}
