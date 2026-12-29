"""Reassemble nightly preview shards in the same order as a local capture."""
import json
import os
from pathlib import Path

from capture import capture_plan


def collect(output, build_seconds):
    parts = sorted(output.glob("manifest-*.json"))
    manifests = [json.loads(part.read_text()) for part in parts]
    results = [item for manifest in manifests for item in manifest["captures"]]
    by_name = {item["name"]: item for item in results}
    names = [name for name, *_ in capture_plan(Path("caelum-desktop"), output)]
    if len(by_name) != len(results) or set(by_name) != set(names):
        raise ValueError("Duplicate, missing or unexpected captures in preview shards")
    for name, item in by_name.items():
        if not item["error"]:
            for suffix in (".png", ".json"):
                if not (output / f"{name}{suffix}").is_file():
                    raise ValueError(f"Missing preview output: {name}{suffix}")
    (output / "manifest.json").write_text(json.dumps({
        "workers": sum(m["workers"] for m in manifests),
        "build_seconds": build_seconds,
        "elapsed_seconds": max(m["elapsed_seconds"] for m in manifests),
        "retries": sum(m["retries"] for m in manifests),
        "expected": len(names),
        "completed": sum(not item["error"] for item in results),
        "captures": [by_name[name] for name in names],
    }, indent=2) + "\n")
    for part in parts:
        part.unlink()


if __name__ == "__main__":
    collect(Path(__file__).resolve().parents[1] / "preview-results", int(os.environ["BUILD_SECONDS"]))
