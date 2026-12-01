#!/usr/bin/env python3
"""Build Rils release artifacts and optionally publish its crates."""

from __future__ import annotations

import argparse
from collections import defaultdict
from datetime import datetime, timedelta, timezone
from email.utils import parsedate_to_datetime
import heapq
import json
import math
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


REPOSITORY_ROOT = Path(__file__).resolve().parent.parent
RATE_LIMIT_BUFFER_SECONDS = 5
DEFAULT_RATE_LIMIT_WAIT_SECONDS = 65
MAX_RATE_LIMIT_RETRIES = 20
RATE_LIMIT_RETRY_PATTERN = re.compile(
    r"try again after\s+([A-Za-z]{3},\s+\d{1,2}\s+[A-Za-z]{3}\s+\d{4}\s+\d{2}:\d{2}:\d{2}\s+[A-Za-z0-9+-]+)",
    re.IGNORECASE,
)
def command_path(name: str) -> str:
    path = shutil.which(name)
    if path is None:
        raise RuntimeError(f"Required command was not found on PATH: {name}")
    return path


def run(command: list[str], *, capture_output: bool = False) -> subprocess.CompletedProcess[str]:
    print("+", subprocess.list2cmdline(command), flush=True)
    return subprocess.run(
        command,
        cwd=REPOSITORY_ROOT,
        check=True,
        capture_output=capture_output,
        text=True,
    )


def assert_clean_worktree(git: str) -> None:
    result = run(
        [git, "status", "--porcelain", "--untracked-files=all"],
        capture_output=True,
    )
    if result.stdout.strip():
        raise RuntimeError(
            "The Git working tree is not clean. Commit or stash changes, "
            "or use --allow-dirty for a local trial run."
        )


def workspace_metadata(cargo: str) -> dict[str, object]:
    result = run(
        [cargo, "metadata", "--format-version", "1", "--no-deps"],
        capture_output=True,
    )
    return json.loads(result.stdout)


def publishable_packages(metadata: dict[str, object]) -> dict[str, dict[str, object]]:
    packages = metadata.get("packages")
    if not isinstance(packages, list):
        raise RuntimeError("cargo metadata did not return a package list")
    publishable = {
        str(package["name"]): package
        for package in packages
        if isinstance(package, dict) and package.get("publish")
    }
    if not publishable:
        raise RuntimeError("workspace has no publishable packages")
    return publishable


def workspace_version(packages: dict[str, dict[str, object]]) -> str:
    versions = {str(package["version"]) for package in packages.values()}
    if len(versions) != 1:
        summary = ", ".join(f"{name}={package['version']}" for name, package in packages.items())
        raise RuntimeError(f"Workspace package versions do not match: {summary}")
    return str(versions.pop())


def is_publish_dependency(
    dependency: dict[str, object],
    packages: dict[str, dict[str, object]],
) -> bool:
    dependency_name = dependency.get("name")
    if dependency_name not in packages or dependency.get("path") is None:
        return False
    # Cargo strips path-only dev-dependencies (represented with req "*") when
    # publishing to crates.io, so only normal, build, and versioned dev
    # dependencies constrain publish order.
    if dependency.get("kind") == "dev" and dependency.get("req") == "*":
        return False
    return True


def publish_order(packages: dict[str, dict[str, object]]) -> list[str]:
    """Return a deterministic dependency-first order for publishable crates."""
    dependents: dict[str, set[str]] = defaultdict(set)
    indegree = {name: 0 for name in packages}
    for name, package in packages.items():
        dependencies = package.get("dependencies", [])
        if not isinstance(dependencies, list):
            continue
        for dependency in dependencies:
            if not isinstance(dependency, dict):
                continue
            if not is_publish_dependency(dependency, packages):
                continue
            dependency_name = str(dependency["name"])
            if name not in dependents[dependency_name]:
                dependents[dependency_name].add(name)
                indegree[name] += 1

    ready = [name for name, degree in indegree.items() if degree == 0]
    heapq.heapify(ready)
    order = []
    while ready:
        name = heapq.heappop(ready)
        order.append(name)
        for dependent in sorted(dependents[name]):
            indegree[dependent] -= 1
            if indegree[dependent] == 0:
                heapq.heappush(ready, dependent)
    if len(order) != len(packages):
        cyclic = sorted(name for name, degree in indegree.items() if degree > 0)
        raise RuntimeError(
            "publishable workspace packages contain a dependency cycle "
            "(use path-only dev-dependencies without a version to break test cycles): "
            + ", ".join(cyclic)
        )
    return order


def crate_is_available(package: str, version: str) -> bool:
    request = Request(
        f"https://crates.io/api/v1/crates/{package}/{version}",
        headers={
            "User-Agent": "rils-release-script/0.1 "
            "(https://github.com/rils-lang/rils)"
        },
    )
    try:
        with urlopen(request, timeout=15) as response:
            return response.status == 200
    except HTTPError as error:
        if error.code == 404:
            return False
        raise RuntimeError(
            f"crates.io returned HTTP {error.code} while checking "
            f"{package} v{version}"
        ) from error
    except URLError as error:
        raise RuntimeError(
            f"Could not check {package} v{version} on crates.io: {error.reason}"
        ) from error


def wait_for_crate(package: str, version: str) -> None:
    maximum_attempts = 30
    for attempt in range(1, maximum_attempts + 1):
        if crate_is_available(package, version):
            return
        if attempt < maximum_attempts:
            print(
                f"Waiting for {package} v{version} to become available on "
                f"crates.io ({attempt}/{maximum_attempts})...",
                flush=True,
            )
            time.sleep(10)
    raise RuntimeError(
        f"{package} v{version} did not become available on crates.io within five minutes."
    )


def is_rate_limit_error(output: str) -> bool:
    lowered = output.lower()
    return (
        "429 too many requests" in lowered
        or "status 429" in lowered
        or "too many new crates" in lowered
    )


def parse_rate_limit_retry_after(
    output: str,
    *,
    now: datetime | None = None,
    buffer_seconds: int = RATE_LIMIT_BUFFER_SECONDS,
) -> tuple[float, datetime] | None:
    if not is_rate_limit_error(output):
        return None
    current = datetime.now(timezone.utc) if now is None else now.astimezone(timezone.utc)
    match = RATE_LIMIT_RETRY_PATTERN.search(output)
    if match is not None:
        try:
            retry_at = parsedate_to_datetime(match.group(1))
        except (TypeError, ValueError):
            retry_at = None
        if retry_at is not None:
            if retry_at.tzinfo is None:
                retry_at = retry_at.replace(tzinfo=timezone.utc)
            else:
                retry_at = retry_at.astimezone(timezone.utc)
            target = retry_at + timedelta(seconds=buffer_seconds)
            wait_seconds = max(float(buffer_seconds), (target - current).total_seconds())
            return wait_seconds, current + timedelta(seconds=wait_seconds)
    wait_seconds = float(DEFAULT_RATE_LIMIT_WAIT_SECONDS)
    return wait_seconds, current + timedelta(seconds=wait_seconds)


def run_streaming(command: list[str]) -> tuple[int, str]:
    print("+", subprocess.list2cmdline(command), flush=True)
    with subprocess.Popen(
        command,
        cwd=REPOSITORY_ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    ) as process:
        output_lines: list[str] = []
        assert process.stdout is not None
        for line in process.stdout:
            sys.stdout.write(line)
            sys.stdout.flush()
            output_lines.append(line)
        return process.wait(), "".join(output_lines)


def publish_crate(
    cargo: str,
    package: str,
    version: str,
    *,
    sleep_fn=time.sleep,
    run_fn=run_streaming,
    now_fn=lambda: datetime.now(timezone.utc),
) -> None:
    command = [cargo, "publish", "-p", package]
    for attempt in range(1, MAX_RATE_LIMIT_RETRIES + 1):
        exit_code, output = run_fn(command)
        if exit_code == 0:
            return
        retry_info = parse_rate_limit_retry_after(output, now=now_fn())
        if retry_info is None:
            raise subprocess.CalledProcessError(exit_code, command, output=output)
        if attempt >= MAX_RATE_LIMIT_RETRIES:
            raise RuntimeError(
                f"crates.io rate limit persisted after {MAX_RATE_LIMIT_RETRIES} retries "
                f"while publishing {package} v{version}"
            )
        wait_seconds, resume_at = retry_info
        local_resume = resume_at.astimezone().strftime("%Y-%m-%d %H:%M:%S %Z")
        utc_resume = resume_at.astimezone(timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")
        print(
            f"Rate limited while publishing {package} v{version}; waiting "
            f"{math.ceil(wait_seconds)}s until {local_resume} ({utc_resume}) "
            f"before retry {attempt}/{MAX_RATE_LIMIT_RETRIES}...",
            flush=True,
        )
        sleep_fn(wait_seconds)


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--allow-dirty",
        action="store_true",
        help="allow uncommitted files for a local trial run",
    )
    parser.add_argument(
        "--publish",
        action="store_true",
        help="publish all workspace packages with publish metadata to crates.io",
    )
    parser.add_argument(
        "--publish-only",
        action="store_true",
        help="skip checks and local packaging, and publish remaining workspace crates to crates.io",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_arguments()
    should_publish = args.publish or args.publish_only
    if args.allow_dirty and should_publish:
        raise RuntimeError("--allow-dirty cannot be combined with --publish or --publish-only")

    cargo = command_path("cargo")
    git = command_path("git")
    if not args.allow_dirty:
        assert_clean_worktree(git)

    metadata = workspace_metadata(cargo)
    packages = publishable_packages(metadata)
    order = publish_order(packages)
    version = workspace_version(packages)
    target_directory = Path(str(metadata["target_directory"]))
    artifact_directory = target_directory / "release-artifacts" / f"v{version}"

    print(f"Preparing Rils v{version}")
    print(f"Publish order: {' -> '.join(order)}")

    if not args.publish_only:
        if artifact_directory.exists():
            shutil.rmtree(artifact_directory)
        artifact_directory.mkdir(parents=True, exist_ok=True)
        print(f"Artifacts: {artifact_directory}")

        run([cargo, "fmt", "--check"])
        run([sys.executable, str(REPOSITORY_ROOT / "tools" / "generate-test-suites.py"), "--check"])
        run([sys.executable, str(REPOSITORY_ROOT / "tools" / "generate-csharp-bindings.py"), "--check"])
        run([cargo, "test", "--workspace"])
        run([cargo, "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
        run([sys.executable, "-m", "unittest", "discover", "-s", "tools/tests"])
        run(
            [
                sys.executable,
                str(REPOSITORY_ROOT / "tools" / "package-rils.py"),
                "--expected-version",
                version,
                "--output-dir",
                str(artifact_directory),
            ]
        )

    if should_publish:
        for index, package in enumerate(order):
            if crate_is_available(package, version):
                print(f"Skipping already published {package} v{version}", flush=True)
                continue
            publish_crate(cargo, package, version)
            if index < len(order) - 1:
                wait_for_crate(package, version)

    if args.publish_only:
        print(f"Rils v{version} crates published successfully.")
        return 0

    print("Rils release completed successfully:")
    for artifact in sorted(artifact_directory.iterdir()):
        if artifact.is_file():
            print(f"  {artifact.name}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"error: {error}", file=sys.stderr)
        raise SystemExit(1) from error
