#!/usr/bin/env python3
"""Run Rils release benchmarks, curated 0.5 suites, or baseline JSON comparisons."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import sys

TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

from benchmark_lib.build import (  # noqa: E402
    RESULTS,
    ROOT,
    benchmark_executable,
    collect_metadata,
    command_output as _command_output,
    dependency_paths,
    validate_dependency_sources,
)
from benchmark_lib.compare import compare_files, render_markdown  # noqa: E402
from benchmark_lib.suites import SUITES, SuiteEntry, run_cold_subprocess_entry, run_suite  # noqa: E402


def command_output(command: list[str]) -> str:
    return _command_output(command, root=ROOT)


def _build_and_validate() -> tuple[Path | None, int]:
    build = subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "-p",
            "rils_bench",
            "--bin",
            "rils-bench",
            "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        text=True,
        capture_output=True,
    )
    if build.returncode:
        sys.stderr.write(build.stderr)
        return None, build.returncode
    try:
        executable = benchmark_executable(build.stdout)
        dependency_file = executable.with_suffix(".d")
        validate_dependency_sources(dependency_file.read_text(encoding="utf-8"), ROOT)
    except (OSError, ValueError) as error:
        print(f"Benchmark source validation failed: {error}", file=sys.stderr)
        return None, 1
    return executable, 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "scenario",
        nargs="?",
        help="Single rils-bench scenario name (omit when using --suite, --compare, or --list-scenarios)",
    )
    parser.add_argument("--list-scenarios", action="store_true", help="List available rils-bench scenarios")
    parser.add_argument(
        "--suite",
        choices=sorted(SUITES),
        help="Run a curated multi-scenario suite and save one combined JSON artifact",
    )
    parser.add_argument(
        "--compare",
        nargs=2,
        metavar=("BASE_JSON", "HEAD_JSON"),
        help="Compare two benchmark JSON files (single scenario, suite, or analyzer) and print Markdown diff",
    )
    parser.add_argument(
        "--threshold-pct",
        type=float,
        default=5.0,
        help="Percentage delta threshold used by --compare to classify improvements/regressions",
    )
    parser.add_argument("--json-out", type=Path, help="Optional JSON output path for --compare")
    parser.add_argument("--output", type=Path, help="Explicit output JSON path for single or --suite runs")
    parser.add_argument("--warmups", type=int, default=3)
    parser.add_argument("--iterations", type=int, default=20)
    parser.add_argument("--warmups-override", type=int, help="Override warmups across all --suite entries")
    parser.add_argument("--iterations-override", type=int, help="Override iterations across all --suite entries")
    parser.add_argument("--work", type=int, default=100_000)
    parser.add_argument("--integer-type", default="i64")
    parser.add_argument("--float-type", choices=["f32", "f64"], default="f64")
    parser.add_argument("--projection-storage", choices=["array", "sequence"], default="sequence")
    parser.add_argument("--projection-depth", type=int, default=0)
    parser.add_argument(
        "--iterator-source",
        choices=[
            "owned-vec",
            "borrowed-vec",
            "borrowed-map",
            "borrowed-array",
            "generator",
            "range",
            "script",
        ],
        default="borrowed-vec",
    )
    parser.add_argument("--iterator-call", choices=["next", "for"], default="next")
    parser.add_argument(
        "--split-operation",
        choices=["create", "for-count", "next-count", "for-len", "next-len"],
        default="for-len",
    )
    parser.add_argument(
        "--cold-subprocess",
        action="store_true",
        help="Run cold-start-probe in fresh subprocesses per iteration",
    )
    return parser


def main() -> int:
    parser = build_parser()
    arguments = parser.parse_args()

    if arguments.compare:
        base_path, head_path = (Path(item) for item in arguments.compare)
        report = compare_files(base_path, head_path, threshold_pct=arguments.threshold_pct)
        print(render_markdown(report))
        if arguments.json_out is not None:
            arguments.json_out.parent.mkdir(parents=True, exist_ok=True)
            arguments.json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        return 0

    if not arguments.list_scenarios and not arguments.suite and not arguments.scenario:
        parser.error("provide a scenario name, --suite, --compare, or --list-scenarios")

    executable, code = _build_and_validate()
    if code or executable is None:
        return code

    if arguments.list_scenarios:
        completed = subprocess.run(
            [str(executable), "--list-scenarios"],
            cwd=ROOT,
            text=True,
            capture_output=True,
        )
        if completed.returncode:
            sys.stderr.write(completed.stderr)
            return completed.returncode
        sys.stdout.write(completed.stdout)
        return 0

    timestamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    metadata = collect_metadata(executable, root=ROOT, output_reader=command_output)

    if arguments.suite:
        try:
            payload = run_suite(
                executable,
                arguments.suite,
                root=ROOT,
                metadata=metadata,
                iterations_override=arguments.iterations_override,
                warmups_override=arguments.warmups_override,
                runner=subprocess.run,
            )
        except (OSError, RuntimeError, ValueError) as error:
            print(f"Suite execution failed: {error}", file=sys.stderr)
            return 1
        output = arguments.output or (RESULTS / f"suite-{arguments.suite}-{timestamp}.json")
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        try:
            print(output.relative_to(ROOT))
        except ValueError:
            print(output)
        return 0

    if arguments.scenario == "cold-start-probe" and arguments.cold_subprocess:
        entry = SuiteEntry(
            key="cold-start-probe",
            scenario="cold-start-probe",
            work=arguments.work,
            warmups=0,
            iterations=arguments.iterations,
            cold_subprocess=True,
        )
        try:
            result = run_cold_subprocess_entry(
                executable,
                entry,
                root=ROOT,
                iterations=arguments.iterations,
                runner=subprocess.run,
            )
        except (OSError, RuntimeError, ValueError) as error:
            print(f"Cold-start benchmark failed: {error}", file=sys.stderr)
            return 1
    else:
        command = [
            str(executable),
            arguments.scenario,
            "--warmups",
            str(arguments.warmups),
            "--iterations",
            str(arguments.iterations),
            "--work",
            str(arguments.work),
            "--integer-type",
            arguments.integer_type,
            "--float-type",
            arguments.float_type,
            "--projection-storage",
            arguments.projection_storage,
            "--projection-depth",
            str(arguments.projection_depth),
            "--iterator-source",
            arguments.iterator_source,
            "--iterator-call",
            arguments.iterator_call,
            "--split-operation",
            arguments.split_operation,
        ]
        completed = subprocess.run(command, cwd=ROOT, text=True, capture_output=True)
        if completed.returncode:
            sys.stderr.write(completed.stderr)
            return completed.returncode
        result = json.loads(completed.stdout)

    result["metadata"] = metadata
    RESULTS.mkdir(parents=True, exist_ok=True)
    numeric_type = result.get("integer_type") or result.get("float_type") or "none"
    case_suffix = ""
    if arguments.scenario.startswith("storage-projection-"):
        case_suffix = f"-{arguments.projection_storage}-depth-{arguments.projection_depth}"
    elif arguments.scenario in ("vm-iterator-next", "ast-iterator-next"):
        case_suffix = f"-{arguments.iterator_source}-{arguments.iterator_call}"
    elif arguments.scenario == "vm-string-split":
        case_suffix = f"-{arguments.split_operation}"
    output = arguments.output or (
        RESULTS / f"{arguments.scenario}-{numeric_type}{case_suffix}-{timestamp}.json"
    )
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    try:
        print(output.relative_to(ROOT))
    except ValueError:
        print(output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
