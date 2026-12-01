from __future__ import annotations

import importlib.util
from pathlib import Path
import shutil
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


if __name__ == "__main__":
    unittest.main()
