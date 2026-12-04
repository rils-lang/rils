"""Curated benchmark suites and fresh-subprocess cold-start aggregation."""

from __future__ import annotations

from dataclasses import dataclass, field
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile
from typing import Any


@dataclass(frozen=True)
class SuiteEntry:
    key: str
    scenario: str
    work: int
    warmups: int = 3
    iterations: int = 15
    extra_args: tuple[str, ...] = field(default_factory=tuple)
    cold_subprocess: bool = False


SMOKE_SUITE: tuple[SuiteEntry, ...] = (
    SuiteEntry("vm-empty-call", "vm-empty-call", work=2_000, warmups=1, iterations=5),
    SuiteEntry("vm-float-loop-f64", "vm-float-loop", work=2_000, warmups=1, iterations=5, extra_args=("--float-type", "f64")),
    SuiteEntry("vm-fib-recursive", "vm-fib-recursive", work=14, warmups=1, iterations=5),
    SuiteEntry("vm-closure-capture", "vm-closure-capture", work=1_000, warmups=1, iterations=5),
    SuiteEntry("vm-hash-map-strings", "vm-hash-map-strings", work=500, warmups=1, iterations=5),
    SuiteEntry("vm-recursive-tree", "vm-recursive-tree", work=7, warmups=1, iterations=5),
    SuiteEntry("vm-host-call-scalars", "vm-host-call-scalars", work=1_000, warmups=1, iterations=5),
    SuiteEntry("vm-instance-handle-loop", "vm-instance-handle-loop", work=1_000, warmups=1, iterations=5),
    SuiteEntry("cold-start-probe", "cold-start-probe", work=10, warmups=0, iterations=3, cold_subprocess=True),
)

CORE_0_5_SUITE: tuple[SuiteEntry, ...] = (
    # Scalar & direct calls
    SuiteEntry("vm-empty-call", "vm-empty-call", work=10_000, warmups=3, iterations=15),
    SuiteEntry("vm-modular-loop", "vm-modular-loop", work=50_000, warmups=3, iterations=15),
    # Floating-point
    SuiteEntry("vm-float-loop-f64", "vm-float-loop", work=20_000, warmups=3, iterations=15, extra_args=("--float-type", "f64")),
    SuiteEntry("vm-float-loop-f32", "vm-float-loop", work=20_000, warmups=3, iterations=15, extra_args=("--float-type", "f32")),
    SuiteEntry("vm-float-dot-f64", "vm-float-dot", work=10_000, warmups=3, iterations=15, extra_args=("--float-type", "f64")),
    # Recursion & deep stacks
    SuiteEntry("vm-fib-recursive", "vm-fib-recursive", work=20, warmups=2, iterations=11),
    SuiteEntry("vm-deep-recursion", "vm-deep-recursion", work=256, warmups=2, iterations=11),
    # Closures & higher-order callbacks
    SuiteEntry("vm-closure-capture", "vm-closure-capture", work=10_000, warmups=2, iterations=11),
    SuiteEntry("vm-hof-callback", "vm-hof-callback", work=10_000, warmups=2, iterations=11),
    SuiteEntry("vm-native-callback", "vm-native-callback", work=5_000, warmups=2, iterations=11),
    # Records, borrows & pattern matching
    SuiteEntry("vm-record-fields", "vm-record-fields", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-record-borrows", "vm-record-borrows", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-variant-match", "vm-variant-match", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-variant-bind", "vm-variant-bind", work=20_000, warmups=2, iterations=11),
    # Collections
    SuiteEntry("vm-vec-push", "vm-vec-push", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-record-vec-push", "vm-record-vec-push", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-hash-map-counts", "vm-hash-map-counts", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-hash-map-strings", "vm-hash-map-strings", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-btree-map-ints", "vm-btree-map-ints", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-btree-map-strings", "vm-btree-map-strings", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-btree-set-ints", "vm-btree-set-ints", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-vec-deque", "vm-vec-deque", work=10_000, warmups=2, iterations=11),
    SuiteEntry("vm-binary-heap", "vm-binary-heap", work=10_000, warmups=2, iterations=11),
    # Native stdlib & iterators
    SuiteEntry("vm-native-len", "vm-native-len", work=20_000, warmups=2, iterations=11),
    SuiteEntry("vm-native-number-returns", "vm-native-number-returns", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-string-split-for-len", "vm-string-split", work=2_000, warmups=2, iterations=11, extra_args=("--split-operation", "for-len")),
    SuiteEntry("vm-string-split-next-len", "vm-string-split", work=2_000, warmups=2, iterations=11, extra_args=("--split-operation", "next-len")),
    # Recursive tree resident memory
    SuiteEntry("vm-recursive-tree", "vm-recursive-tree", work=10, warmups=2, iterations=11),
    # Lifecycle: compile / decode+verify / link / cold-start
    SuiteEntry("compile-small", "compile-small", work=10, warmups=2, iterations=11),
    SuiteEntry("compile-medium", "compile-medium", work=3, warmups=2, iterations=11),
    SuiteEntry("load-record-fields", "load-record-fields", work=1, warmups=2, iterations=11),
    SuiteEntry("link-host", "link-host", work=200, warmups=2, iterations=11),
    SuiteEntry("cold-start-probe", "cold-start-probe", work=10, warmups=0, iterations=7, cold_subprocess=True),
    # Rust host boundary
    SuiteEntry("vm-host-call-scalars", "vm-host-call-scalars", work=10_000, warmups=2, iterations=11),
    SuiteEntry("vm-host-call-strings", "vm-host-call-strings", work=5_000, warmups=2, iterations=11),
    SuiteEntry("host-call-script-loop", "host-call-script-loop", work=1_000, warmups=2, iterations=11),
    SuiteEntry("vm-instance-call-loop", "vm-instance-call-loop", work=1_000, warmups=2, iterations=11),
    SuiteEntry("vm-instance-handle-loop", "vm-instance-handle-loop", work=1_000, warmups=2, iterations=11),
    SuiteEntry("vm-typed-host-call-scalars", "vm-typed-host-call-scalars", work=10_000, warmups=2, iterations=11),
    SuiteEntry("vm-typed-host-call-strings", "vm-typed-host-call-strings", work=5_000, warmups=2, iterations=11),
    SuiteEntry("vm-typed-fn-loop", "vm-typed-fn-loop", work=1_000, warmups=2, iterations=11),
)

FULL_0_5_SUITE: tuple[SuiteEntry, ...] = CORE_0_5_SUITE + (
    SuiteEntry("vm-iterator-borrowed-vec-next", "vm-iterator-next", work=2_000, warmups=2, iterations=11, extra_args=("--iterator-source", "borrowed-vec", "--iterator-call", "next")),
    SuiteEntry("vm-iterator-borrowed-map-next", "vm-iterator-next", work=1_000, warmups=2, iterations=11, extra_args=("--iterator-source", "borrowed-map", "--iterator-call", "next")),
    SuiteEntry("vm-iterator-generator-next", "vm-iterator-next", work=2_000, warmups=2, iterations=11, extra_args=("--iterator-source", "generator", "--iterator-call", "next")),
    SuiteEntry("sequence-build", "sequence-build", work=50_000, warmups=2, iterations=11),
    SuiteEntry("storage-projection-read-d0", "storage-projection-read", work=50_000, warmups=2, iterations=11, extra_args=("--projection-storage", "sequence", "--projection-depth", "0")),
    SuiteEntry("storage-projection-read-d8", "storage-projection-read", work=50_000, warmups=2, iterations=11, extra_args=("--projection-storage", "sequence", "--projection-depth", "8")),
)

SUITES: dict[str, tuple[SuiteEntry, ...]] = {
    "smoke": SMOKE_SUITE,
    "0.5-core": CORE_0_5_SUITE,
    "0.5-full": FULL_0_5_SUITE,
}


def run_cold_subprocess_entry(
    executable: Path,
    entry: SuiteEntry,
    *,
    root: Path,
    iterations: int,
    runner=subprocess.run,
) -> dict[str, Any]:
    """Run fresh processes against one precompiled image to measure true cold start."""
    with tempfile.TemporaryDirectory(prefix="rils-cold-start-") as tmp_dir:
        image_path = Path(tmp_dir) / "cold_start.rilsbc"
        prep = runner(
            [str(executable), "--write-cold-start-image", str(image_path)],
            cwd=root,
            text=True,
            capture_output=True,
        )
        if prep.returncode:
            raise RuntimeError(f"failed to prepare cold-start image: {prep.stderr.strip()}")

        rows: list[dict[str, Any]] = []
        for _ in range(iterations):
            completed = runner(
                [
                    str(executable),
                    entry.scenario,
                    "--image-file",
                    str(image_path),
                    "--warmups",
                    "0",
                    "--iterations",
                    "1",
                    "--work",
                    str(entry.work),
                    *entry.extra_args,
                ],
                cwd=root,
                text=True,
                capture_output=True,
            )
            if completed.returncode:
                raise RuntimeError(
                    f"cold-start sample failed for {entry.key}: {completed.stderr.strip()}"
                )
            rows.append(json.loads(completed.stdout))
        return aggregate_cold_samples(rows, entry)


def aggregate_cold_samples(rows: list[dict[str, Any]], entry: SuiteEntry) -> dict[str, Any]:
    if not rows:
        raise ValueError("cold-start aggregation requires at least one sample")
    elapsed = sorted(int(row["median_ns"]) for row in rows)
    p95_index = max(0, math.ceil(len(elapsed) * 0.95) - 1)
    first = rows[0]

    def median_int(field: str) -> int:
        values = sorted(int(row[field]) for row in rows)
        return values[len(values) // 2]

    def median_opt(field: str) -> int | None:
        values = sorted(int(row[field]) for row in rows if row.get(field) is not None)
        return values[len(values) // 2] if values else None

    phase_names = sorted({name for row in rows for name in (row.get("phases") or {})})
    phases = None
    if phase_names:
        phases = {}
        for name in phase_names:
            values = sorted(int(row["phases"][name]) for row in rows if name in (row.get("phases") or {}))
            phases[name] = values[len(values) // 2]

    return {
        "schema_version": first.get("schema_version", 2),
        "scenario": entry.scenario,
        "case": "cold-subprocess:compile_medium.rils",
        "integer_type": first.get("integer_type"),
        "float_type": first.get("float_type"),
        "storage": first.get("storage"),
        "image_bytes": first.get("image_bytes"),
        "work": entry.work,
        "warmups": 0,
        "samples": len(rows),
        "min_ns": elapsed[0],
        "median_ns": elapsed[len(elapsed) // 2],
        "p95_ns": elapsed[p95_index],
        "max_ns": elapsed[-1],
        "mean_ns": int(statistics.mean(elapsed)),
        "median_allocations": median_int("median_allocations"),
        "median_allocated_bytes": median_int("median_allocated_bytes"),
        "median_deallocated_bytes": median_int("median_deallocated_bytes"),
        "median_peak_live_bytes": median_int("median_peak_live_bytes"),
        "rss_bytes": median_opt("rss_bytes"),
        "peak_rss_bytes": median_opt("peak_rss_bytes"),
        "phases": phases,
    }


def run_suite(
    executable: Path,
    suite_name: str,
    *,
    root: Path,
    metadata: dict[str, Any],
    iterations_override: int | None = None,
    warmups_override: int | None = None,
    runner=subprocess.run,
) -> dict[str, Any]:
    entries = SUITES[suite_name]
    results: dict[str, dict[str, Any]] = {}
    for index, entry in enumerate(entries, start=1):
        iterations = iterations_override or entry.iterations
        warmups = entry.warmups if warmups_override is None else warmups_override
        print(f"[{index}/{len(entries)}] {entry.key} (work={entry.work}, samples={iterations})", flush=True)
        if entry.cold_subprocess:
            results[entry.key] = run_cold_subprocess_entry(
                executable,
                entry,
                root=root,
                iterations=iterations,
                runner=runner,
            )
            continue
        command = [
            str(executable),
            entry.scenario,
            "--warmups",
            str(warmups),
            "--iterations",
            str(iterations),
            "--work",
            str(entry.work),
            *entry.extra_args,
        ]
        completed = runner(command, cwd=root, text=True, capture_output=True)
        if completed.returncode:
            raise RuntimeError(f"scenario {entry.key} failed: {completed.stderr.strip()}")
        results[entry.key] = json.loads(completed.stdout)

    return {
        "schema_version": 2,
        "kind": "suite",
        "suite": suite_name,
        "metadata": metadata,
        "results": results,
    }
