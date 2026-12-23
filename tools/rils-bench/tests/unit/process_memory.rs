use super::{current, parse_proc_status};

#[test]
fn parses_linux_proc_status_rss_and_hwm_fields() {
    let sample = "\
Name:\trils-bench
VmPeak:\t   90124 kB
VmSize:\t   88400 kB
VmHWM:\t   16384 kB
VmRSS:\t   12288 kB
";
    let memory = parse_proc_status(sample);
    assert_eq!(memory.rss_bytes, Some(12_288 * 1024));
    assert_eq!(memory.peak_rss_bytes, Some(16_384 * 1024));
}

#[test]
fn current_process_memory_succeeds_without_panicking() {
    let memory = current();
    if cfg!(any(windows, target_os = "linux")) {
        assert!(memory.rss_bytes.is_some_and(|bytes| bytes > 0));
        assert!(memory.peak_rss_bytes.is_some_and(|bytes| bytes > 0));
    }
}
