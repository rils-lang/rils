//! Zero-dependency process resident memory (RSS) sampling for benchmark runs.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub(crate) struct ProcessMemory {
    pub(crate) rss_bytes: Option<u64>,
    pub(crate) peak_rss_bytes: Option<u64>,
}

pub(crate) fn current() -> ProcessMemory {
    imp::current()
}

#[cfg(windows)]
mod imp {
    use core::ffi::c_void;
    use std::mem::{MaybeUninit, size_of};

    use super::ProcessMemory;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    pub(super) fn current() -> ProcessMemory {
        let mut counters = MaybeUninit::<ProcessMemoryCounters>::zeroed();
        let size = size_of::<ProcessMemoryCounters>() as u32;
        let ok = unsafe {
            let process = GetCurrentProcess();
            K32GetProcessMemoryInfo(process, counters.as_mut_ptr(), size)
        };
        if ok == 0 {
            return ProcessMemory::default();
        }
        let counters = unsafe { counters.assume_init() };
        ProcessMemory {
            rss_bytes: Some(counters.working_set_size as u64),
            peak_rss_bytes: Some(counters.peak_working_set_size as u64),
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;

    use super::{ProcessMemory, parse_proc_status};

    pub(super) fn current() -> ProcessMemory {
        let Ok(contents) = fs::read_to_string("/proc/self/status") else {
            return ProcessMemory::default();
        };
        parse_proc_status(&contents)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::ProcessMemory;

    pub(super) fn current() -> ProcessMemory {
        ProcessMemory::default()
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_status(contents: &str) -> ProcessMemory {
    let mut rss_bytes = None;
    let mut peak_rss_bytes = None;
    for line in contents.lines() {
        if let Some(value) = line.strip_prefix("VmRSS:") {
            rss_bytes = parse_kib_field(value);
        } else if let Some(value) = line.strip_prefix("VmHWM:") {
            peak_rss_bytes = parse_kib_field(value);
        }
    }
    ProcessMemory {
        rss_bytes,
        peak_rss_bytes,
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_kib_field(value: &str) -> Option<u64> {
    value
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .and_then(|kib| kib.checked_mul(1024))
}

#[cfg(test)]
#[path = "../tests/unit/process_memory.rs"]
mod tests;
