"""Deterministic multi-module Rils workspace generator and LSP/RSS benchmark."""

from __future__ import annotations

from pathlib import Path
import tempfile
import time

from .memory import sample_process_memory
from .protocol import Client


def _position(text: str, needle: str) -> dict[str, int]:
    before = text[: text.index(needle)]
    return {"line": before.count("\n"), "character": len(before.rsplit("\n", 1)[-1])}


def generate_workspace(root: Path, module_count: int) -> dict[str, Path]:
    """Generate a self-contained multi-module Rils project with traits and re-exports."""
    if module_count < 2:
        raise ValueError("module_count must be at least 2")
    src = root / "src"
    src.mkdir(parents=True, exist_ok=True)
    (root / "rils.toml").write_text(
        '[project]\nname = "large_bench"\nsrc = "src"\n',
        encoding="utf-8",
    )
    common = src / "common.rils"
    common.write_text(
        "pub trait Metric {\n"
        "    fn score(&self) -> i32;\n"
        "}\n\n"
        "pub struct BaseRecord {\n"
        "    pub id: i32,\n"
        "    pub weight: i32,\n"
        "}\n\n"
        "impl Metric for BaseRecord {\n"
        "    fn score(&self) -> i32 {\n"
        "        self.id + self.weight * 3\n"
        "    }\n"
        "}\n",
        encoding="utf-8",
    )

    for index in range(module_count):
        lines = ["use crate::common::{BaseRecord, Metric};"]
        if index > 0 and index % 4 != 0:
            prev = index - 1
            lines.append(f"use crate::mod_{prev:03d}::compute_{prev:03d};")
        lines.extend(
            [
                "",
                f"pub struct Item{index:03d} {{",
                "    pub base: BaseRecord,",
                "    pub bonus: i32,",
                "}",
                "",
                f"impl Item{index:03d} {{",
                "    fn total(&self) -> i32 {",
                "        self.base.score() + self.bonus",
                "    }",
                "}",
                "",
                f"impl Metric for Item{index:03d} {{",
                "    fn score(&self) -> i32 {",
                "        self.total()",
                "    }",
                "}",
                "",
                f"pub fn compute_{index:03d}(seed: i32) -> i32 {{",
                f"    let item = Item{index:03d} {{",
                f"        base: BaseRecord {{ id: seed, weight: {(index % 17) + 1} }},",
                f"        bonus: {(index % 11) + 2},",
                "    };",
            ]
        )
        if index > 0 and index % 4 != 0:
            prev = index - 1
            lines.append(f"    item.total() + compute_{prev:03d}(seed)")
        else:
            lines.append("    item.total()")
        lines.append("}")
        (src / f"mod_{index:03d}.rils").write_text("\n".join(lines) + "\n", encoding="utf-8")

    last = module_count - 1
    facade = src / "facade.rils"
    facade.write_text(
        "pub use crate::mod_000::{Item000, compute_000};\n"
        f"pub use crate::mod_{last:03d}::{{Item{last:03d}, compute_{last:03d}}};\n",
        encoding="utf-8",
    )

    main_lines = [
        "use crate::common::{BaseRecord, Metric};",
        f"use crate::facade::{{Item000, Item{last:03d}, compute_000, compute_{last:03d}}};",
    ]
    for index in range(1, module_count - 1, max(1, module_count // 12)):
        main_lines.append(f"use crate::mod_{index:03d}::compute_{index:03d};")
    main_lines.extend(
        [
            "",
            "fn main() -> i32 {",
            "    let first = Item000 { base: BaseRecord { id: 1, weight: 2 }, bonus: 3 };",
            f"    let tail = Item{last:03d} {{ base: BaseRecord {{ id: 4, weight: 5 }}, bonus: 6 }};",
            "    let sum = compute_000(7) + compute_{:03d}(9) + first.score() + tail.score();".format(last),
        ]
    )
    for index in range(1, module_count - 1, max(1, module_count // 12)):
        main_lines.append(f"    let _part_{index:03d} = compute_{index:03d}({index});")
    main_lines.extend(["    sum", "}"])
    main_file = src / "main.rils"
    main_file.write_text("\n".join(main_lines) + "\n", encoding="utf-8")

    return {
        "root": root,
        "main": main_file,
        "first_module": src / "mod_000.rils",
        "facade": facade,
    }


def large_project_sample(executable: Path, repo_root: Path, module_count: int) -> dict[str, float]:
    """Measure cold load, RSS, completion, and incremental edits on a multi-module project."""
    with tempfile.TemporaryDirectory(prefix="rils-analyzer-large-") as tmp_dir:
        paths = generate_workspace(Path(tmp_dir).resolve(), module_count)
        workspace_root = paths["root"]
        main_path = paths["main"]
        first_mod = paths["first_module"]
        main_text = main_path.read_text(encoding="utf-8")
        mod_text = first_mod.read_text(encoding="utf-8")

        def_params = {
            "textDocument": {"uri": main_path.as_uri()},
            "position": _position(main_text, "compute_000(7)"),
        }
        comp_pos = _position(main_text, "score() + tail")
        comp_params = {
            "textDocument": {"uri": main_path.as_uri()},
            "position": comp_pos,
        }
        hover_params = {
            "textDocument": {"uri": main_path.as_uri()},
            "position": _position(main_text, "sum ="),
        }

        started = time.perf_counter()
        client = Client(executable, repo_root)
        try:
            client.request("initialize", {"capabilities": {}, "rootUri": workspace_root.as_uri()})
            client.notify("initialized", {})
            client.notify(
                "textDocument/didOpen",
                {
                    "textDocument": {
                        "uri": main_path.as_uri(),
                        "version": 1,
                        "languageId": "rils",
                        "text": main_text,
                    }
                },
            )
            location = client.request("textDocument/definition", def_params)
            assert location and location["uri"].lower() == first_mod.as_uri().lower(), location
            cold_ms = (time.perf_counter() - started) * 1000.0
            cold_mem = sample_process_memory(client.process.pid)

            comp_started = time.perf_counter()
            items = client.request("textDocument/completion", comp_params)
            completion_ms = (time.perf_counter() - comp_started) * 1000.0
            assert any(item.get("filterText", item["label"]) == "score" for item in items), items

            # Body edit in leaf module mod_000.rils
            client.notify(
                "textDocument/didOpen",
                {
                    "textDocument": {
                        "uri": first_mod.as_uri(),
                        "version": 1,
                        "languageId": "rils",
                        "text": mod_text,
                    }
                },
            )
            edited_body = mod_text.replace("bonus: 2,", "bonus: 3,", 1)
            assert edited_body != mod_text
            body_started = time.perf_counter()
            client.notify(
                "textDocument/didChange",
                {
                    "textDocument": {"uri": first_mod.as_uri(), "version": 2},
                    "contentChanges": [{"text": edited_body}],
                },
            )
            hovered = client.request("textDocument/hover", hover_params)
            body_edit_ms = (time.perf_counter() - body_started) * 1000.0
            assert hovered and "sum" in hovered["contents"]["value"], hovered

            # Signature/item addition in mod_000.rils (forces cross-module re-check)
            edited_sig = edited_body + "\npub fn extra_000(v: i32) -> i32 { v + 1 }\n"
            sig_started = time.perf_counter()
            client.notify(
                "textDocument/didChange",
                {
                    "textDocument": {"uri": first_mod.as_uri(), "version": 3},
                    "contentChanges": [{"text": edited_sig}],
                },
            )
            hovered = client.request("textDocument/hover", hover_params)
            sig_edit_ms = (time.perf_counter() - sig_started) * 1000.0
            assert hovered and "sum" in hovered["contents"]["value"], hovered

            after_mem = sample_process_memory(client.process.pid)
            row: dict[str, float] = {
                "large_cold_ms": cold_ms,
                "large_completion_ms": completion_ms,
                "large_body_edit_hover_ms": body_edit_ms,
                "large_signature_edit_hover_ms": sig_edit_ms,
            }
            if cold_mem["rss_bytes"] is not None:
                row["large_rss_bytes"] = float(cold_mem["rss_bytes"])
            if cold_mem["peak_rss_bytes"] is not None:
                row["large_peak_rss_bytes"] = float(cold_mem["peak_rss_bytes"])
            if after_mem["rss_bytes"] is not None:
                row["large_after_edits_rss_bytes"] = float(after_mem["rss_bytes"])
            if after_mem["peak_rss_bytes"] is not None:
                row["large_after_edits_peak_rss_bytes"] = float(after_mem["peak_rss_bytes"])
            return row
        finally:
            client.close()
