from __future__ import annotations

from datetime import datetime, timezone
import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import unittest


SCRIPT_PATH = Path(__file__).resolve().parents[1] / "release-rils.py"
SPEC = importlib.util.spec_from_file_location("release_rils", SCRIPT_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError(f"Cannot load {SCRIPT_PATH}")
release_rils = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = release_rils
SPEC.loader.exec_module(release_rils)


class ReleaseRilsTests(unittest.TestCase):
    def test_publish_order_ignores_path_only_dev_dependency_cycles(self) -> None:
        packages = {
            "rils_value": {
                "name": "rils_value",
                "dependencies": [
                    {
                        "name": "rils_stdlib",
                        "kind": "dev",
                        "req": "*",
                        "path": "/repo/crates/rils_stdlib",
                    }
                ],
            },
            "rils_stdlib": {
                "name": "rils_stdlib",
                "dependencies": [
                    {
                        "name": "rils_value",
                        "kind": None,
                        "req": "^0.4.0",
                        "path": "/repo/crates/rils_value",
                    }
                ],
            },
        }

        self.assertEqual(
            release_rils.publish_order(packages),
            ["rils_value", "rils_stdlib"],
        )

    def test_publish_order_respects_versioned_dev_dependencies(self) -> None:
        packages = {
            "crate_a": {
                "name": "crate_a",
                "dependencies": [
                    {
                        "name": "crate_b",
                        "kind": "dev",
                        "req": "^0.4.0",
                        "path": "/repo/crates/crate_b",
                    }
                ],
            },
            "crate_b": {
                "name": "crate_b",
                "dependencies": [],
            },
        }

        self.assertEqual(
            release_rils.publish_order(packages),
            ["crate_b", "crate_a"],
        )

    def test_publish_order_rejects_versioned_dev_dependency_cycles(self) -> None:
        packages = {
            "rils_value": {
                "name": "rils_value",
                "dependencies": [
                    {
                        "name": "rils_stdlib",
                        "kind": "dev",
                        "req": "^0.4.0",
                        "path": "/repo/crates/rils_stdlib",
                    }
                ],
            },
            "rils_stdlib": {
                "name": "rils_stdlib",
                "dependencies": [
                    {
                        "name": "rils_value",
                        "kind": None,
                        "req": "^0.4.0",
                        "path": "/repo/crates/rils_value",
                    }
                ],
            },
        }

        with self.assertRaisesRegex(RuntimeError, "dependency cycle"):
            release_rils.publish_order(packages)

    def test_publish_order_deduplicates_repeated_dependency_edges(self) -> None:
        packages = {
            "core_dep": {
                "name": "core_dep",
                "dependencies": [],
            },
            "consumer": {
                "name": "consumer",
                "dependencies": [
                    {
                        "name": "core_dep",
                        "kind": None,
                        "req": "^0.4.0",
                        "path": "/repo/crates/core_dep",
                    },
                    {
                        "name": "core_dep",
                        "kind": "build",
                        "req": "^0.4.0",
                        "path": "/repo/crates/core_dep",
                    },
                ],
            },
        }

        self.assertEqual(
            release_rils.publish_order(packages),
            ["core_dep", "consumer"],
        )

    def test_workspace_publish_order_is_acyclic(self) -> None:
        cargo = shutil.which("cargo")
        self.assertIsNotNone(cargo)
        assert cargo is not None
        metadata = release_rils.workspace_metadata(cargo)
        packages = release_rils.publishable_packages(metadata)
        order = release_rils.publish_order(packages)
        self.assertEqual(len(order), len(packages))
        self.assertEqual(order[-1], "rils")

    def test_parse_rate_limit_retry_after_reads_crates_io_timestamp(self) -> None:
        output = (
            "Caused by:\n"
            "  the remote server responded with an error (status 429 Too Many Requests): "
            "You have published too many new crates in a short period of time. "
            "Please try again after Tue, 01 Dec 2026 17:22:28 GMT and see "
            "https://crates.io/docs/rate-limits for more details.\n"
        )
        now = datetime(2026, 12, 1, 17, 18, 28, tzinfo=timezone.utc)
        parsed = release_rils.parse_rate_limit_retry_after(output, now=now, buffer_seconds=5)
        self.assertIsNotNone(parsed)
        assert parsed is not None
        wait_seconds, resume_at = parsed
        self.assertEqual(wait_seconds, 245.0)
        self.assertEqual(resume_at, datetime(2026, 12, 1, 17, 22, 33, tzinfo=timezone.utc))

    def test_parse_rate_limit_retry_after_falls_back_without_timestamp(self) -> None:
        now = datetime(2026, 12, 1, 17, 18, 28, tzinfo=timezone.utc)
        parsed = release_rils.parse_rate_limit_retry_after(
            "error (status 429 Too Many Requests)", now=now
        )
        self.assertIsNotNone(parsed)
        assert parsed is not None
        wait_seconds, _ = parsed
        self.assertEqual(wait_seconds, float(release_rils.DEFAULT_RATE_LIMIT_WAIT_SECONDS))

    def test_parse_rate_limit_retry_after_ignores_non_rate_limit_errors(self) -> None:
        self.assertIsNone(
            release_rils.parse_rate_limit_retry_after(
                "error: failed to verify package tarball"
            )
        )

    def test_publish_crate_retries_after_rate_limit_then_succeeds(self) -> None:
        now = datetime(2026, 12, 1, 17, 20, 0, tzinfo=timezone.utc)
        responses = iter(
            [
                (
                    101,
                    "status 429 Too Many Requests: Please try again after "
                    "Tue, 01 Dec 2026 17:21:00 GMT and see https://crates.io/docs/rate-limits",
                ),
                (0, "Uploaded rils_value v0.4.0\n"),
            ]
        )
        sleeps: list[float] = []
        commands: list[list[str]] = []

        def fake_run(command: list[str]) -> tuple[int, str]:
            commands.append(command)
            return next(responses)

        release_rils.publish_crate(
            "cargo",
            "rils_value",
            "0.4.0",
            sleep_fn=sleeps.append,
            run_fn=fake_run,
            now_fn=lambda: now,
        )
        self.assertEqual(commands, [["cargo", "publish", "-p", "rils_value"]] * 2)
        self.assertEqual(sleeps, [65.0])

    def test_publish_crate_fails_immediately_on_non_rate_limit_error(self) -> None:
        sleeps: list[float] = []

        with self.assertRaises(subprocess.CalledProcessError):
            release_rils.publish_crate(
                "cargo",
                "rils_value",
                "0.4.0",
                sleep_fn=sleeps.append,
                run_fn=lambda _cmd: (101, "error: invalid manifest"),
            )
        self.assertEqual(sleeps, [])


if __name__ == "__main__":
    unittest.main()
