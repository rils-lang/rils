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


if __name__ == "__main__":
    unittest.main()
