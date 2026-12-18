import importlib.util
from pathlib import Path
import unittest


def load_release_rils():
    script = Path(__file__).resolve().parent.parent / "release-rils.py"
    spec = importlib.util.spec_from_file_location("release_rils", script)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class ReleaseRilsTests(unittest.TestCase):
    def test_publish_order_ignores_dev_dependency_cycles(self) -> None:
        release_rils = load_release_rils()
        packages = {
            "core_lib": {
                "name": "core_lib",
                "version": "0.5.0",
                "publish": ["crates-io"],
                "dependencies": [
                    {"name": "app_lib", "path": "../app_lib", "kind": "dev"},
                ],
            },
            "app_lib": {
                "name": "app_lib",
                "version": "0.5.0",
                "publish": ["crates-io"],
                "dependencies": [
                    {"name": "core_lib", "path": "../core_lib", "kind": None},
                ],
            },
        }
        self.assertEqual(release_rils.publish_order(packages), ["core_lib", "app_lib"])

    def test_publish_order_still_rejects_normal_dependency_cycles(self) -> None:
        release_rils = load_release_rils()
        packages = {
            "a": {
                "name": "a",
                "version": "0.5.0",
                "publish": ["crates-io"],
                "dependencies": [{"name": "b", "path": "../b", "kind": None}],
            },
            "b": {
                "name": "b",
                "version": "0.5.0",
                "publish": ["crates-io"],
                "dependencies": [{"name": "a", "path": "../a", "kind": None}],
            },
        }
        with self.assertRaisesRegex(RuntimeError, "dependency cycle"):
            release_rils.publish_order(packages)


if __name__ == "__main__":
    unittest.main()
