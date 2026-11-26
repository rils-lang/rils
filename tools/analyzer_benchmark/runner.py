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
BASE64 = ROOT / "examples/base64"


def position(text, needle):
    before = text[:text.index(needle)]
    return {"line": before.count("\n"), "character": len(before.rsplit("\n", 1)[-1])}


def body_edit_sample(client, uri, original, version):
    results = {}
    text = original
    for name, before, after, binding in [
        ("literal", "251u8", "252u8", "edited_url"),
        ("rename", "edited_url", "attachment_codec", "attachment_codec"),
    ]:
        assert before in text
        text = text.replace(before, after)
        version += 1
        hover = {"textDocument": {"uri": uri}, "position": position(text, binding + " =")}
        diagnostics_at = None
        latest = False

        def observe(message):
            nonlocal diagnostics_at, latest
            if message["method"] == "textDocument/publishDiagnostics":
                diagnostics_at = time.perf_counter()
                params = message["params"]
                if params["uri"].lower() == uri.lower() and params.get("version", version) == version:
                    assert not params["diagnostics"], params
                    latest = True

        started = time.perf_counter()
        client.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}],
        })
        hovered = client.request("textDocument/hover", hover, on_notification=observe)
        finished = time.perf_counter()
        assert latest and binding + ": codec::Base64" in hovered["contents"]["value"], hovered
        results.update({
            f"{name}_edit_hover_ms": (finished - started) * 1000,
            f"{name}_to_diagnostics_ms": (diagnostics_at - started) * 1000,
            f"{name}_after_diagnostics_ms": (finished - diagnostics_at) * 1000,
        })
    return results


def typing_sample(executable, edits):
    """Measure delivery through stdio, including backpressure from a busy server."""
    main = BASE64 / "src/main.rils"
    original = main.read_text(encoding="utf-8").replace("    let data_url", "    \n    let data_url", 1)
    uri = main.as_uri()
    client = Client(executable, ROOT)
    try:
        capabilities = client.request("initialize", {"capabilities": {}, "rootUri": BASE64.as_uri()})
        incremental = capabilities["capabilities"]["textDocumentSync"] == 2
        client.notify("initialized", {})
        client.notify("textDocument/didOpen", {"textDocument": {
            "uri": uri, "version": 1, "languageId": "rils", "text": original,
        }})
        hover = {"textDocument": {"uri": uri}, "position": position(original, "data_url =")}
        assert client.request("textDocument/hover", hover)
        cursor = position(original, "\n    let data_url")
        offset = original.index("\n    let data_url")
        entry = "attachment.".rjust(edits)
        # Each subsequent edit is one actual keypress, ending at the dot.
        first_key_len = len(entry) - edits + 1
        keys = [entry[:first_key_len], *entry[first_key_len:]]
        text = original

        def insert(key, version):
            nonlocal text, offset, cursor
            text = text[:offset] + key + text[offset:]
            change = {"range": {"start": cursor, "end": cursor}, "text": key} if incremental else {"text": text}
            client.notify("textDocument/didChange", {
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [change],
            })
            offset += len(key)
            cursor = {**cursor, "character": cursor["character"] + len(key)}

        def complete():
            result = client.request("textDocument/completion", {"textDocument": {"uri": uri}, "position": cursor})
            assert any(item.get("filterText", item["label"]) == "len" for item in result), result

        started = time.perf_counter()
        for n, key in enumerate(keys):
            if n:
                time.sleep(0.015)
            insert(key, n + 2)
        requested = time.perf_counter()
        complete()
        finished = time.perf_counter()
        # Also query between keys, so batching alone cannot hide per-edit latency.
        prefix_started = time.perf_counter()
        for version, key in enumerate("le", edits + 2):
            insert(key, version)
            complete()
        prefix_ms = (time.perf_counter() - prefix_started) * 1000 / 2
        valid = original.replace("data_url", "edited_url")
        hover["position"] = position(valid, "edited_url =")
        hover_started = time.perf_counter()
        client.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": edits + 4}, "contentChanges": [{"text": valid}],
        })
        hovered = client.request("textDocument/hover", hover)
        hover_ms = (time.perf_counter() - hover_started) * 1000
        assert "edited_url" in hovered["contents"]["value"], hovered
        # Start both body edits from complete, already analyzed revisions.
        body_edits = body_edit_sample(client, uri, valid, edits + 4)
        return body_edits | {"typing_total_ms": (finished - started) * 1000,
                "typing_completion_ms": (finished - requested) * 1000,
                "prefix_edit_completion_ms": prefix_ms, "valid_edit_hover_ms": hover_ms}
    finally:
        client.close()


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
    parser.add_argument("--typing-edits", type=int, default=12)
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9_-]+", args.label):
        parser.error("label must contain only letters, digits, underscores or hyphens")
    if min(args.iterations, args.queries, args.edits, args.typing_edits) < 1:
        parser.error("all sample counts must be positive")
    executable = args.executable.resolve(strict=True)
    samples = [sample(executable, args.queries, args.edits) | typing_sample(executable, args.typing_edits)
               for _ in range(args.iterations)]
    record = {
        "label": args.label, "executable": str(executable),
        "executable_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
        "revision": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True)),
        "platform": platform.platform(), "fixture": str(FIXTURE.relative_to(ROOT)),
        "queries_per_sample": args.queries, "edits_per_sample": args.edits,
        "typing_fixture": str(BASE64.relative_to(ROOT)), "typing_edits_per_sample": args.typing_edits,
        "typing_interval_ms": 15,
        "samples": samples,
        "median": {name: statistics.median(row[name] for row in samples) for name in samples[0]},
    }
    output = ROOT / "target/benchmarks" / f"analyzer-{args.label}.json"
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"result": str(output), "median": record["median"]}, indent=2))
