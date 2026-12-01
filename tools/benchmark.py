#!/usr/bin/env python3
"""Run an opt-in Rils release benchmark and save a machine-local JSON result."""

from __future__ import annotations

import argparse
import json
import ntpath
import platform
import posixpath
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath, PureWindowsPath


ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "target" / "benchmarks"


def command_output(command: list[str]) -> str:
    return subprocess.check_output(command, cwd=ROOT, text=True).strip()


def dependency_paths(dep_info: str) -> list[str]:
    """Read the first Make dependency rule without consuming Windows separators."""
    logical = re.sub(r"\\\r?\n", " ", dep_info)
    rule = next((line for line in logical.splitlines() if line.strip()), "")
    separator = re.search(r"(?<!\\):(?=\s|$)", rule)
    if separator is None:
        raise ValueError("benchmark dependency file has no target rule")
    words, word = [], []
    dependencies = rule[separator.end():]
    index = 0
    while index < len(dependencies):
        char = dependencies[index]
        if char == "\\" and index + 1 < len(dependencies):
            following = dependencies[index + 1]
            if following in " \t#:":
                word.append(following)
                index += 2
                continue
        if char == "#":
            break
        if char.isspace():
            if word:
                words.append("".join(word).replace("$$", "$"))
                word = []
        else:
            word.append(char)
        index += 1
    if word:
        words.append("".join(word).replace("$$", "$"))
    return words


def validate_dependency_sources(dep_info: str, root: str | Path) -> None:
    """Reject local dependencies from another checkout, including nested archives."""
    root_text = str(root)
    windows = bool(PureWindowsPath(root_text).drive)
    path_type = PureWindowsPath if windows else PurePosixPath
    normalize = ntpath.normpath if windows else posixpath.normpath
    expected = path_type(normalize(root_text))
    found = set()
    for dependency in dependency_paths(dep_info):
        path = path_type(normalize(dependency))
        if not path.is_absolute():
            path = path_type(normalize(str(expected / path)))
        parts = path.parts
        compared = tuple(part.casefold() for part in parts) if windows else parts
        for index in range(len(parts) - 3, -1, -1):
            pair = compared[index:index + 2]
            kind = None
            if pair[0] == "crates" and pair[1].startswith("rils_"):
                kind = "crates/rils_*"
            elif pair == ("tools", "rils-bench"):
                kind = "tools/rils-bench"
            if kind is None:
                continue
            source_root = path_type(*parts[:index])
            if source_root != expected:
                raise ValueError(
                    f"benchmark artifact uses source outside the current checkout: {path}; "
                    f"expected source root {expected}, found {source_root}. "
                    "Rebuild the local packages for this checkout before benchmarking; "
                    "no performance result was saved and no cache was removed."
                )
            found.add(kind)
            break
    if found != {"crates/rils_*", "tools/rils-bench"}:
        raise ValueError("benchmark dependency file does not identify both local crates and tool sources")


def benchmark_executable(build_output: str) -> Path:
    """Cargo reports the real artifact path, including configured target directories."""
    for line in build_output.splitlines():
        message = json.loads(line)
        if (
            message.get("reason") == "compiler-artifact"
            and message.get("target", {}).get("name") == "rils-bench"
            and message.get("executable")
        ):
            return Path(message["executable"])
    raise ValueError("Cargo did not report the rils-bench executable")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "scenario",
        choices=["vm-empty-call", "vm-counter-loop", "vm-integer-loop", "vm-modular-loop", "vm-record-fields", "vm-record-fields-stripped", "ast-variant-match", "vm-variant-match", "vm-variant-match-stripped", "load-record-fields", "load-record-fields-stripped",
                 "vm-family-loop", "vm-mixed-family-loop", "vm-hash-map-counts", "vm-vec-push", "vm-record-vec-push", "vm-record-borrows", "vm-record-read", "vm-record-write", "ast-record-read", "ast-record-write", "ast-record-match", "vm-record-match",
                 "vm-variant-tag", "vm-variant-miss", "vm-variant-bind",
                 "vm-native-len", "load-native-len", "vm-string-split",
                 "vm-native-number-returns", "vm-native-string-returns", "vm-native-iterator-returns", "vm-iterator-next", "ast-iterator-next", "sequence-build", "sequence-index", "sequence-mutate", "sequence-into-iter", "sequence-empty-headers", "storage-projection-read", "storage-projection-write"],
    )
    parser.add_argument("--warmups", type=int, default=3)
    parser.add_argument("--iterations", type=int, default=20)
    parser.add_argument("--work", type=int, default=100_000)
    parser.add_argument("--projection-storage", choices=["array", "sequence"], default="sequence")
    parser.add_argument("--projection-depth", type=int, default=0)
    parser.add_argument("--iterator-source", choices=["owned-vec", "borrowed-vec", "borrowed-map", "borrowed-array", "generator", "range", "script"], default="borrowed-vec")
    parser.add_argument("--iterator-call", choices=["next", "for"], default="next")
    parser.add_argument("--split-operation", choices=["create", "for-count", "next-count", "for-len", "next-len"], default="for-len")
    parser.add_argument(
        "--integer-type",
        default="i64",
    )
    arguments = parser.parse_args()

    build = subprocess.run(
        ["cargo", "build", "--release", "-p", "rils_bench", "--bin", "rils-bench", "--message-format=json-render-diagnostics"],
        cwd=ROOT, text=True, capture_output=True,
    )
    if build.returncode:
        sys.stderr.write(build.stderr)
        return build.returncode
    try:
        executable = benchmark_executable(build.stdout)
        dependency_file = executable.with_suffix(".d")
        validate_dependency_sources(dependency_file.read_text(encoding="utf-8"), ROOT)
    except (OSError, ValueError) as error:
        print(f"Benchmark source validation failed: {error}", file=sys.stderr)
        return 1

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
    timestamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    result["metadata"] = {
        "commit": command_output(["git", "rev-parse", "HEAD"]),
        "dirty": bool(command_output(["git", "status", "--porcelain"])),
        "rustc": command_output(["rustc", "--version"]),
        "platform": platform.platform(),
        "python": platform.python_version(),
    }
    RESULTS.mkdir(parents=True, exist_ok=True)
    integer_type = result.get("integer_type") or "none"
    case_suffix = ""
    if arguments.scenario.startswith("storage-projection-"):
        case_suffix = f"-{arguments.projection_storage}-depth-{arguments.projection_depth}"
    elif arguments.scenario in ("vm-iterator-next", "ast-iterator-next"):
        case_suffix = f"-{arguments.iterator_source}-{arguments.iterator_call}"
    elif arguments.scenario == "vm-string-split":
        case_suffix = f"-{arguments.split_operation}"
    output = RESULTS / f"{arguments.scenario}-{integer_type}{case_suffix}-{timestamp}.json"
    output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(output.relative_to(ROOT))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
