from __future__ import annotations

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parents[1]
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

from analyzer_benchmark.large_project import generate_workspace  # noqa: E402
from analyzer_benchmark.memory import current_process_memory, parse_linux_proc_status  # noqa: E402


class AnalyzerBenchmarkTests(unittest.TestCase):
    def test_parse_linux_proc_status_extracts_rss_and_peak(self) -> None:
        sample = "Name:\trils-analyzer\nVmHWM:\t  65536 kB\nVmRSS:\t  49152 kB\n"
        self.assertEqual(
            parse_linux_proc_status(sample),
            {"rss_bytes": 49152 * 1024, "peak_rss_bytes": 65536 * 1024},
        )

    def test_current_process_memory_returns_positive_rss_on_windows_and_linux(self) -> None:
        memory = current_process_memory()
        if sys.platform == "win32" or sys.platform.startswith("linux"):
            self.assertIsNotNone(memory["rss_bytes"])
            self.assertGreater(memory["rss_bytes"], 0)
            self.assertIsNotNone(memory["peak_rss_bytes"])
            self.assertGreater(memory["peak_rss_bytes"], 0)

    def test_generate_workspace_creates_expected_module_graph(self) -> None:
        with tempfile.TemporaryDirectory(prefix="rils-large-test-") as tmp_dir:
            paths = generate_workspace(Path(tmp_dir), 10)
            self.assertTrue((paths["root"] / "rils.toml").is_file())
            self.assertTrue(paths["main"].is_file())
            self.assertTrue(paths["facade"].is_file())
            self.assertTrue(paths["first_module"].is_file())
            self.assertTrue((paths["root"] / "src" / "mod_009.rils").is_file())
            main_text = paths["main"].read_text(encoding="utf-8")
            self.assertIn("compute_000(7)", main_text)
            self.assertIn("Item009", main_text)


if __name__ == "__main__":
    unittest.main()
