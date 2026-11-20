"""Cold workspace load, repeated module completion and live source edits."""
import argparse
import hashlib
import json
import platform
import re
import statistics
import subprocess
import time
from pathlib import Path

from .protocol import Client

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "tools/rils-analyzer/tests/fixtures/reexports/one"


def position(text, needle):
    before = text[:text.index(needle)]
    return {"line": before.count("\n"), "character": len(before.rsplit("\n", 1)[-1])}


def sample(executable, queries, edits):
    main = FIXTURE / "src/main.rils"
    origin = FIXTURE / "src/origin.rils"
    text = main.read_text(encoding="utf-8")
    definition = {"textDocument": {"uri": main.as_uri()}, "position": position(text, "calculate(41)")}
    completion = {"textDocument": {"uri": main.as_uri()}, "position": position(text, "calculate, Data")}
    started = time.perf_counter()
    client = Client(executable, ROOT)
    try:
        client.request("initialize", {"capabilities": {}, "rootUri": FIXTURE.as_uri()})
        client.notify("initialized", {})
        location = client.request("textDocument/definition", definition)
        assert location and location["uri"].lower() == origin.as_uri().lower(), location
        cold = (time.perf_counter() - started) * 1000
        result = client.request("textDocument/completion", completion)
        assert any(item.get("filterText") == "calculate" for item in result), result
        started = time.perf_counter()
        for _ in range(queries):
            client.request("textDocument/completion", completion)
        warm = (time.perf_counter() - started) * 1000 / queries
        original = origin.read_text(encoding="utf-8")
        started = time.perf_counter()
        for version in range(1, edits + 1):
            client.notify("textDocument/didChange", {
                "textDocument": {"uri": origin.as_uri(), "version": version},
                "contentChanges": [{"text": original + f"\n// revision {version}\n"}],
            })
            location = client.request("textDocument/definition", definition)
            assert location and location["uri"].lower() == origin.as_uri().lower(), location
        edit = (time.perf_counter() - started) * 1000 / edits
        return {"cold_ms": cold, "completion_ms": warm, "edit_ms": edit}
    finally:
        client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", type=Path, required=True, help="release analyzer executable")
    parser.add_argument("--label", required=True)
    parser.add_argument("--iterations", type=int, default=5)
    parser.add_argument("--queries", type=int, default=20)
    parser.add_argument("--edits", type=int, default=5)
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9_-]+", args.label):
        parser.error("label must contain only letters, digits, underscores or hyphens")
    if min(args.iterations, args.queries, args.edits) < 1:
        parser.error("all sample counts must be positive")
    executable = args.executable.resolve(strict=True)
    samples = [sample(executable, args.queries, args.edits) for _ in range(args.iterations)]
    record = {
        "label": args.label, "executable": str(executable),
        "executable_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
        "revision": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True)),
        "platform": platform.platform(), "fixture": str(FIXTURE.relative_to(ROOT)),
        "queries_per_sample": args.queries, "edits_per_sample": args.edits,
        "samples": samples,
        "median": {name: statistics.median(row[name] for row in samples) for name in samples[0]},
    }
    output = ROOT / "target/benchmarks" / f"analyzer-{args.label}.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": str(output), "median": record["median"]}, indent=2))
