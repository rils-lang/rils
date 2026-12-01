from __future__ import annotations

import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch


SCRIPT_PATH = Path(__file__).resolve().parents[1] / "benchmark.py"
SPEC = importlib.util.spec_from_file_location("benchmark", SCRIPT_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError(f"Cannot load {SCRIPT_PATH}")
benchmark = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = benchmark
SPEC.loader.exec_module(benchmark)


class BenchmarkSourceTests(unittest.TestCase):
    def test_windows_separators_escaped_spaces_and_case_are_preserved(self) -> None:
        dep_info = (
            r"D:\shared\release\rils-bench.exe: "
            r"D:\Rils\ checkout\crates\rils_execution\src\lib.rs "
            r"d:/Rils\ checkout/tools/rils-bench/src/main.rs"
        )
        self.assertEqual(
            benchmark.dependency_paths(dep_info),
            [r"D:\Rils checkout\crates\rils_execution\src\lib.rs",
             "d:/Rils checkout/tools/rils-bench/src/main.rs"],
        )
        benchmark.validate_dependency_sources(dep_info, r"d:\rils checkout")

    def test_posix_escaped_spaces_and_continuations_use_only_target_dependencies(self) -> None:
        dep_info = (
            "/cache/release/rils-bench: /work/rils\\ checkout/crates/rils_value/src/lib.rs \\\n"
            " /work/rils\\ checkout/tools/rils-bench/src/main.rs\n\n"
            "/old/crates/rils_value/src/lib.rs:\n"
        )
        benchmark.validate_dependency_sources(dep_info, "/work/rils checkout")

    def test_relative_dependencies_resolve_against_the_current_root(self) -> None:
        for root, dependencies in [
            ("/work/rils", "./crates/rils_value/src/lib.rs tools/rils-bench/src/main.rs"),
            (r"D:\rils", r"crates\rils_value\src\lib.rs tools\rils-bench\src\main.rs"),
        ]:
            with self.subTest(root=root):
                benchmark.validate_dependency_sources("rils-bench: " + dependencies, root)

    def test_foreign_local_crate_or_tool_is_rejected_even_under_the_current_root(self) -> None:
        for root, old_root, separator in [
            ("/work/rils", "/work/rils/target/old", "/"),
            ("/work/rils", "/work/rils-old", "/"),
            (r"D:\rils", r"D:\rils\target\old", "\\"),
            (r"D:\rils", r"D:\rils-old", "\\"),
        ]:
            for stale_part in ["crate", "tool"]:
                with self.subTest(root=root, old_root=old_root, stale_part=stale_part):
                    crate_root = old_root if stale_part == "crate" else root
                    tool_root = old_root if stale_part == "tool" else root
                    dependencies = (
                        crate_root + separator + "crates/rils_value/src/lib.rs" + " "
                        + tool_root + separator + "tools/rils-bench/src/main.rs"
                    )
                    with self.assertRaisesRegex(ValueError, "outside the current checkout"):
                        benchmark.validate_dependency_sources("rils-bench: " + dependencies, root)

    def test_missing_or_incomplete_dependency_evidence_fails_closed(self) -> None:
        for dep_info in ["", "rils-bench:", "rils-bench: tools/rils-bench/src/main.rs"]:
            with self.subTest(dep_info=dep_info), self.assertRaises(ValueError):
                benchmark.validate_dependency_sources(dep_info, "/work/rils")

    def test_actual_cargo_artifact_path_selects_custom_target_directory(self) -> None:
        executable = str(Path("custom-cache") / "target-platform" / "release" / "rils-bench.exe")
        output = "\n".join(json.dumps(message) for message in [
            {"reason": "compiler-artifact", "target": {"name": "rils_value"}},
            {"reason": "compiler-artifact", "target": {"name": "rils-bench"},
             "executable": executable, "fresh": True},
            {"reason": "build-finished", "success": True},
        ])
        self.assertEqual(benchmark.benchmark_executable(output), Path(executable))

    def test_stale_artifact_does_not_execute_or_write_performance_metadata(self) -> None:
        output = json.dumps({
            "reason": "compiler-artifact", "target": {"name": "rils-bench"},
            "executable": str(Path("custom-cache") / "release" / "rils-bench.exe"),
        })
        completed = subprocess.CompletedProcess([], 0, stdout=output, stderr="")
        stale = "rils-bench: /old/crates/rils_value/src/lib.rs /old/tools/rils-bench/src/main.rs"
        with (
            patch.object(sys, "argv", ["benchmark.py", "vm-empty-call"]),
            patch.object(benchmark.subprocess, "run", return_value=completed) as run,
            patch.object(benchmark, "ROOT", Path("/current")),
            patch.object(Path, "read_text", return_value=stale),
            patch.object(Path, "write_text") as write,
            patch.object(benchmark, "command_output") as metadata,
            patch.object(sys, "stderr", new_callable=io.StringIO) as error,
        ):
            self.assertEqual(benchmark.main(), 1)
            self.assertEqual(run.call_count, 1, "only the build may run")
            metadata.assert_not_called()
            write.assert_not_called()
            self.assertIn("source validation failed", error.getvalue())


class BenchmarkCompareAndSuiteTests(unittest.TestCase):
    def test_compare_documents_computes_deltas_geomean_and_markdown(self) -> None:
        from benchmark_lib.compare import compare_documents, render_markdown

        base = {
            "schema_version": 2,
            "kind": "suite",
            "suite": "smoke",
            "results": {
                "vm-float-loop-f64": {
                    "median_ns": 10_000_000,
                    "median_allocations": 1_000,
                    "median_allocated_bytes": 64_000,
                    "median_peak_live_bytes": 16_000,
                    "rss_bytes": 20_000_000,
                },
                "vm-empty-call": {
                    "median_ns": 1_000_000,
                    "median_allocations": 20,
                    "median_allocated_bytes": 4_000,
                    "median_peak_live_bytes": 2_000,
                },
                "cold-start-probe": {
                    "median_ns": 4_000_000,
                    "median_allocations": 500,
                    "median_allocated_bytes": 50_000,
                    "median_peak_live_bytes": 20_000,
                    "phases": {"decode_verify_ns": 2_000_000, "execute_ns": 1_000_000},
                },
            },
        }
        head = {
            "schema_version": 2,
            "kind": "suite",
            "suite": "smoke",
            "results": {
                "vm-float-loop-f64": {
                    "median_ns": 2_500_000,
                    "median_allocations": 10,
                    "median_allocated_bytes": 1_000,
                    "median_peak_live_bytes": 4_000,
                    "rss_bytes": 18_000_000,
                },
                "vm-empty-call": {
                    "median_ns": 1_200_000,
                    "median_allocations": 20,
                    "median_allocated_bytes": 4_000,
                    "median_peak_live_bytes": 2_000,
                },
                "cold-start-probe": {
                    "median_ns": 4_000_000,
                    "median_allocations": 500,
                    "median_allocated_bytes": 50_000,
                    "median_peak_live_bytes": 20_000,
                    "phases": {"decode_verify_ns": 1_000_000, "execute_ns": 1_000_000},
                },
            },
        }
        report = compare_documents(base, head, threshold_pct=5.0)
        self.assertEqual(report["matched_count"], 3)
        self.assertEqual(report["improvements"], ["vm-float-loop-f64"])
        self.assertEqual(report["regressions"], ["vm-empty-call"])
        self.assertIsNotNone(report["geomean_speedup"])
        rows = {row["key"]: row for row in report["rows"]}
        self.assertAlmostEqual(rows["vm-float-loop-f64"]["speedup"], 4.0)
        self.assertAlmostEqual(rows["vm-float-loop-f64"]["time_delta_pct"], -75.0)
        self.assertAlmostEqual(
            rows["cold-start-probe"]["phases"]["decode_verify_ns"]["delta_pct"], -50.0
        )
        markdown = render_markdown(report)
        self.assertIn("`vm-float-loop-f64`", markdown)
        self.assertIn("geomean speedup", markdown)

    def test_aggregate_cold_samples_computes_medians_and_phases(self) -> None:
        from benchmark_lib.suites import SuiteEntry, aggregate_cold_samples

        entry = SuiteEntry("cold-start-probe", "cold-start-probe", work=10, warmups=0, iterations=3, cold_subprocess=True)
        samples = [
            {
                "schema_version": 2,
                "image_bytes": 1200,
                "median_ns": 3_000,
                "median_allocations": 30,
                "median_allocated_bytes": 3000,
                "median_deallocated_bytes": 2000,
                "median_peak_live_bytes": 1000,
                "rss_bytes": 10_000,
                "peak_rss_bytes": 12_000,
                "phases": {"init_host_ns": 300, "decode_verify_ns": 900},
            },
            {
                "schema_version": 2,
                "image_bytes": 1200,
                "median_ns": 1_000,
                "median_allocations": 10,
                "median_allocated_bytes": 1000,
                "median_deallocated_bytes": 800,
                "median_peak_live_bytes": 500,
                "rss_bytes": 8_000,
                "peak_rss_bytes": 9_000,
                "phases": {"init_host_ns": 100, "decode_verify_ns": 500},
            },
            {
                "schema_version": 2,
                "image_bytes": 1200,
                "median_ns": 2_000,
                "median_allocations": 20,
                "median_allocated_bytes": 2000,
                "median_deallocated_bytes": 1500,
                "median_peak_live_bytes": 750,
                "rss_bytes": 9_000,
                "peak_rss_bytes": 11_000,
                "phases": {"init_host_ns": 200, "decode_verify_ns": 700},
            },
        ]
        result = aggregate_cold_samples(samples, entry)
        self.assertEqual(result["samples"], 3)
        self.assertEqual(result["min_ns"], 1_000)
        self.assertEqual(result["median_ns"], 2_000)
        self.assertEqual(result["max_ns"], 3_000)
        self.assertEqual(result["rss_bytes"], 9_000)
        self.assertEqual(result["phases"], {"decode_verify_ns": 700, "init_host_ns": 200})


if __name__ == "__main__":
    unittest.main()
