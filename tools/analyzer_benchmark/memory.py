"""Zero-dependency OS process RSS sampling for child analyzer processes."""

from __future__ import annotations

import ctypes
import os
from pathlib import Path
import subprocess
import sys


def parse_linux_proc_status(contents: str) -> dict[str, int | None]:
    rss_bytes = None
    peak_rss_bytes = None
    for line in contents.splitlines():
        if line.startswith("VmRSS:"):
            rss_bytes = _parse_kib(line.split(":", 1)[1])
        elif line.startswith("VmHWM:"):
            peak_rss_bytes = _parse_kib(line.split(":", 1)[1])
    return {"rss_bytes": rss_bytes, "peak_rss_bytes": peak_rss_bytes}


def _parse_kib(text: str) -> int | None:
    fields = text.split()
    if not fields:
        return None
    try:
        return int(fields[0]) * 1024
    except ValueError:
        return None


def sample_process_memory(pid: int) -> dict[str, int | None]:
    """Return current and peak RSS bytes for the given live process ID."""
    if sys.platform == "win32":
        return _sample_windows(pid)
    if sys.platform.startswith("linux"):
        path = Path(f"/proc/{pid}/status")
        if path.is_file():
            return parse_linux_proc_status(path.read_text(encoding="utf-8", errors="ignore"))
        return {"rss_bytes": None, "peak_rss_bytes": None}
    if sys.platform == "darwin":
        try:
            output = subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True).strip()
            rss_bytes = int(output) * 1024 if output else None
            return {"rss_bytes": rss_bytes, "peak_rss_bytes": None}
        except (OSError, ValueError, subprocess.SubprocessError):
            return {"rss_bytes": None, "peak_rss_bytes": None}
    return {"rss_bytes": None, "peak_rss_bytes": None}


def _sample_windows(pid: int) -> dict[str, int | None]:
    class ProcessMemoryCounters(ctypes.Structure):
        _fields_ = [
            ("cb", ctypes.c_uint32),
            ("PageFaultCount", ctypes.c_uint32),
            ("PeakWorkingSetSize", ctypes.c_size_t),
            ("WorkingSetSize", ctypes.c_size_t),
            ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
            ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
            ("PagefileUsage", ctypes.c_size_t),
            ("PeakPagefileUsage", ctypes.c_size_t),
        ]

    PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
    PROCESS_VM_READ = 0x0010
    kernel32 = ctypes.windll.kernel32
    kernel32.OpenProcess.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_uint32]
    kernel32.OpenProcess.restype = ctypes.c_void_p
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    kernel32.CloseHandle.restype = ctypes.c_int
    kernel32.K32GetProcessMemoryInfo.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(ProcessMemoryCounters),
        ctypes.c_uint32,
    ]
    kernel32.K32GetProcessMemoryInfo.restype = ctypes.c_int

    handle = kernel32.OpenProcess(
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
        False,
        pid,
    )
    if not handle:
        return {"rss_bytes": None, "peak_rss_bytes": None}
    try:
        counters = ProcessMemoryCounters()
        counters.cb = ctypes.sizeof(ProcessMemoryCounters)
        ok = kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        if not ok:
            return {"rss_bytes": None, "peak_rss_bytes": None}
        return {
            "rss_bytes": int(counters.WorkingSetSize),
            "peak_rss_bytes": int(counters.PeakWorkingSetSize),
        }
    finally:
        kernel32.CloseHandle(handle)


def current_process_memory() -> dict[str, int | None]:
    return sample_process_memory(os.getpid())
