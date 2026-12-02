"""Build and dependency-source validation for tools/rils-bench."""

from __future__ import annotations

import hashlib
import json
import ntpath
import platform
import posixpath
import re
import subprocess
from pathlib import Path, PurePosixPath, PureWindowsPath


ROOT = Path(__file__).resolve().parents[2]
RESULTS = ROOT / "target" / "benchmarks"


def command_output(command: list[str], *, root: Path = ROOT) -> str:
    return subprocess.check_output(command, cwd=root, text=True).strip()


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
        raise ValueError(
            "benchmark dependency file does not identify both local crates and tool sources"
        )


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


def collect_metadata(
    executable: Path | None = None,
    *,
    root: Path = ROOT,
    output_reader=command_output,
) -> dict[str, object]:
    metadata: dict[str, object] = {
        "commit": output_reader(["git", "rev-parse", "HEAD"]),
        "dirty": bool(output_reader(["git", "status", "--porcelain"])),
        "rustc": output_reader(["rustc", "--version"]),
        "platform": platform.platform(),
        "python": platform.python_version(),
    }
    if executable is not None and executable.is_file():
        metadata["executable_sha256"] = hashlib.sha256(executable.read_bytes()).hexdigest()
    return metadata
