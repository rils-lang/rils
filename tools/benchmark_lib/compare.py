"""Compare baseline and candidate benchmark JSON artifacts (single, suite, or analyzer)."""

from __future__ import annotations

import json
import math
from pathlib import Path
from typing import Any


def normalize_entries(document: dict[str, Any]) -> dict[str, dict[str, Any]]:
    """Normalize suite, single-scenario, or analyzer JSON into key -> metrics."""
    if document.get("kind") == "suite" and isinstance(document.get("results"), dict):
        return {str(key): value for key, value in document["results"].items()}
    if "scenario" in document and "median_ns" in document:
        return {str(document["scenario"]): document}
    if "median" in document and isinstance(document["median"], dict):
        entries: dict[str, dict[str, Any]] = {}
        for metric, value in document["median"].items():
            if metric.endswith("_ms"):
                entries[f"analyzer:{metric}"] = {"median_ns": float(value) * 1_000_000.0}
            elif metric.endswith("_bytes"):
                entries[f"analyzer:{metric}"] = {"rss_bytes": int(value)}
        return entries
    raise ValueError("unrecognized benchmark JSON format")


def pct_delta(base: float | int | None, head: float | int | None) -> float | None:
    if base is None or head is None:
        return None
    if base == 0:
        return 0.0 if head == 0 else None
    return ((float(head) - float(base)) / float(base)) * 100.0


def compare_documents(
    base: dict[str, Any],
    head: dict[str, Any],
    *,
    threshold_pct: float = 5.0,
) -> dict[str, Any]:
    base_entries = normalize_entries(base)
    head_entries = normalize_entries(head)
    matched = sorted(set(base_entries) & set(head_entries))
    only_base = sorted(set(base_entries) - set(head_entries))
    only_head = sorted(set(head_entries) - set(base_entries))

    rows: list[dict[str, Any]] = []
    ratios: list[float] = []
    regressions: list[str] = []
    improvements: list[str] = []

    for key in matched:
        b = base_entries[key]
        h = head_entries[key]
        b_ns = b.get("median_ns")
        h_ns = h.get("median_ns")
        time_pct = pct_delta(b_ns, h_ns)
        speedup = (float(b_ns) / float(h_ns)) if (b_ns and h_ns and h_ns > 0) else None
        if speedup is not None and speedup > 0:
            ratios.append(speedup)

        alloc_pct = pct_delta(b.get("median_allocations"), h.get("median_allocations"))
        bytes_pct = pct_delta(b.get("median_allocated_bytes"), h.get("median_allocated_bytes"))
        peak_pct = pct_delta(b.get("median_peak_live_bytes"), h.get("median_peak_live_bytes"))
        rss_pct = pct_delta(b.get("rss_bytes"), h.get("rss_bytes"))

        b_storage = b.get("storage") or {}
        h_storage = h.get("storage") or {}
        retained_pct = pct_delta(
            b_storage.get("retained_heap_bytes"),
            h_storage.get("retained_heap_bytes"),
        )

        status = "neutral"
        if time_pct is not None:
            if time_pct >= threshold_pct:
                status = "regression"
                regressions.append(key)
            elif time_pct <= -threshold_pct:
                status = "improvement"
                improvements.append(key)

        phase_deltas: dict[str, dict[str, Any]] = {}
        b_phases = b.get("phases") or {}
        h_phases = h.get("phases") or {}
        for phase in sorted(set(b_phases) & set(h_phases)):
            phase_deltas[phase] = {
                "base_ns": b_phases[phase],
                "head_ns": h_phases[phase],
                "delta_pct": pct_delta(b_phases[phase], h_phases[phase]),
            }

        rows.append(
            {
                "key": key,
                "status": status,
                "base_median_ns": b_ns,
                "head_median_ns": h_ns,
                "time_delta_pct": time_pct,
                "speedup": speedup,
                "base_allocations": b.get("median_allocations"),
                "head_allocations": h.get("median_allocations"),
                "alloc_delta_pct": alloc_pct,
                "base_allocated_bytes": b.get("median_allocated_bytes"),
                "head_allocated_bytes": h.get("median_allocated_bytes"),
                "bytes_delta_pct": bytes_pct,
                "peak_live_delta_pct": peak_pct,
                "rss_delta_pct": rss_pct,
                "retained_heap_delta_pct": retained_pct,
                "phases": phase_deltas or None,
            }
        )

    geomean_speedup = (
        math.exp(sum(math.log(r) for r in ratios) / len(ratios)) if ratios else None
    )

    return {
        "schema_version": 2,
        "kind": "comparison",
        "base_metadata": base.get("metadata"),
        "head_metadata": head.get("metadata"),
        "threshold_pct": threshold_pct,
        "matched_count": len(matched),
        "only_base": only_base,
        "only_head": only_head,
        "geomean_speedup": geomean_speedup,
        "improvements": improvements,
        "regressions": regressions,
        "rows": rows,
    }


def format_ns(value: float | int | None) -> str:
    if value is None:
        return "-"
    ns = float(value)
    if ns >= 1_000_000_000:
        return f"{ns / 1_000_000_000:.2f} s"
    if ns >= 1_000_000:
        return f"{ns / 1_000_000:.2f} ms"
    if ns >= 1_000:
        return f"{ns / 1_000:.1f} us"
    return f"{ns:.0f} ns"


def format_pct(value: float | None) -> str:
    if value is None:
        return "-"
    sign = "+" if value > 0 else ""
    return f"{sign}{value:.1f}%"


def render_markdown(report: dict[str, Any]) -> str:
    lines = [
        "| Scenario | Base | Head | Time Δ | Speedup | Allocs Δ | Alloc Bytes Δ | Peak Live Δ | Status |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |",
    ]
    for row in report["rows"]:
        speedup = f"{row['speedup']:.2f}x" if row["speedup"] is not None else "-"
        lines.append(
            f"| `{row['key']}` | {format_ns(row['base_median_ns'])} | "
            f"{format_ns(row['head_median_ns'])} | {format_pct(row['time_delta_pct'])} | "
            f"{speedup} | {format_pct(row['alloc_delta_pct'])} | "
            f"{format_pct(row['bytes_delta_pct'])} | {format_pct(row['peak_live_delta_pct'])} | "
            f"{row['status']} |"
        )
    if report["geomean_speedup"] is not None:
        lines.append("")
        lines.append(
            f"**Summary**: {report['matched_count']} matched scenarios, "
            f"geomean speedup **{report['geomean_speedup']:.2f}x**, "
            f"improvements: {len(report['improvements'])}, "
            f"regressions (>= {report['threshold_pct']:.1f}%): {len(report['regressions'])}."
        )
    return "\n".join(lines)


def compare_files(
    base_path: Path,
    head_path: Path,
    *,
    threshold_pct: float = 5.0,
) -> dict[str, Any]:
    base = json.loads(base_path.read_text(encoding="utf-8"))
    head = json.loads(head_path.read_text(encoding="utf-8"))
    return compare_documents(base, head, threshold_pct=threshold_pct)
