#!/usr/bin/env python3
"""Reconstruct the frozen ablation fixture store without running any trial.

The published harness.py is the historical runner. This script only checks the
frozen inputs and reconstructs f/, s/, p/, wt/, c/ and empty result folders in a
new external store. It never invokes OpenCode, Cargo tests, or a model.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import secrets
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_REPO = HERE.parents[2]
GIT_ENV = {
    "GIT_AUTHOR_NAME": "Caelum Audit",
    "GIT_AUTHOR_EMAIL": "audit@example.invalid",
    "GIT_COMMITTER_NAME": "Caelum Audit",
    "GIT_COMMITTER_EMAIL": "audit@example.invalid",
    "GIT_AUTHOR_DATE": "2000-01-01T00:00:00+0000",
    "GIT_COMMITTER_DATE": "2000-01-01T00:00:00+0000",
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_SYSTEM": os.devnull,
}
FILES = [
    "task.md",
    "AGENTS.full.md",
    "AGENTS.domain.md",
    "AGENTS.minimal.md",
    "markdown_paths.txt",
    "manifest.json",
    "audit_probe.rs",
    "checksums.json",
]
MARKDOWN_REFS = [
    "docs/architecture.md",
    "docs/contributing.md",
    "docs/opencode.md",
    "docs/security.md",
]


class SetupError(RuntimeError):
    pass


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_git(repo: Path, *args: str, env: dict[str, str] | None = None) -> str:
    merged = dict(os.environ)
    merged.update(GIT_ENV)
    merged.update(env or {})
    return subprocess.check_output(
        ["git", "-C", str(repo), *args], text=True, env=merged
    ).strip()


def archive_baseline(repo: Path, baseline: str, dest: Path) -> None:
    dest.mkdir()
    archive = subprocess.check_output(["git", "-C", str(repo), "archive", baseline])
    subprocess.run(["tar", "-x", "-C", str(dest)], input=archive, check=True)


def verify_frozen(repo: Path) -> tuple[dict, dict]:
    checks_path = HERE / "checksums.json"
    if not checks_path.is_file():
        raise SetupError("checksums.json is missing")
    checks = json.loads(checks_path.read_text())
    prereg_path = repo / "scripts/audit/prereg.json"
    manifest_path = HERE / "manifest.json"
    if not prereg_path.is_file() or not manifest_path.is_file():
        raise SetupError("prereg.json or manifest.json is missing")
    if digest(prereg_path) != checks["prereg_sha256"]:
        raise SetupError("prereg.json does not match the frozen SHA-256")
    if digest(manifest_path) != checks["manifest_sha256"]:
        raise SetupError("manifest.json does not match the frozen SHA-256")
    for name, key in [
        ("task.md", "task_sha256"),
        ("AGENTS.full.md", "agents_full_sha256"),
        ("AGENTS.domain.md", "agents_domain_sha256"),
        ("AGENTS.minimal.md", "agents_minimal_sha256"),
        ("audit_probe.rs", "probe_sha256"),
        ("markdown_paths.txt", "markdown_paths_sha256"),
        ("harness.py", "harness_sha256"),
    ]:
        if digest(HERE / name) != checks[key]:
            raise SetupError(f"{name} does not match the frozen SHA-256")
    prereg = json.loads(prereg_path.read_text())
    manifest = json.loads(manifest_path.read_text())
    if prereg["baseline"]["commit"] != manifest["baseline"]:
        raise SetupError("prereg baseline and manifest baseline differ")
    if prereg["arms"]["full"]["agents_md_sha256"] != manifest["agents_full_sha256"]:
        raise SetupError("prereg and manifest AGENTS hashes differ")
    return prereg, manifest


def verify_baseline(repo: Path, manifest: dict) -> None:
    baseline = manifest["baseline"]
    subprocess.run(
        ["git", "-C", str(repo), "cat-file", "-e", f"{baseline}^{{commit}}"],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    tree = run_git(repo, "rev-parse", f"{baseline}^{{tree}}")
    if tree != manifest["baseline_tree"]:
        raise SetupError("baseline tree does not match manifest")
    for arm in ("full", "domain", "minimal"):
        if arm not in manifest["arm_trees"] or arm not in manifest["arm_commits"]:
            raise SetupError(f"manifest is missing arm {arm}")


def build_arm(base: Path, f: Path, dest: Path, arm: str, manifest: dict) -> None:
    shutil.copytree(base, dest)
    if arm != "full":
        for rel in manifest["markdown_paths"]:
            target = dest / rel
            if target.exists():
                target.unlink()
        if arm == "domain":
            (dest / "AGENTS.md").write_bytes((f / "AGENTS.domain.md").read_bytes())
            for rel in MARKDOWN_REFS:
                target = dest / rel
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes((f / "refs" / rel).read_bytes())
        elif arm == "minimal":
            (dest / "AGENTS.md").write_bytes((f / "AGENTS.minimal.md").read_bytes())
        else:
            raise SetupError(f"unknown arm {arm}")
    subprocess.run(
        ["git", "init", "-q", "-b", "main", str(dest)],
        check=True,
        env={**os.environ, **GIT_ENV},
    )
    for key, value in [
        ("user.name", "Caelum Audit"),
        ("user.email", "audit@example.invalid"),
        ("commit.gpgsign", "false"),
        ("tag.gpgsign", "false"),
        ("core.hooksPath", os.devnull),
    ]:
        run_git(dest, "config", key, value)
    run_git(dest, "add", "-A")
    run_git(dest, "commit", "-q", "--no-verify", "-m", "baseline")
    tree = run_git(dest, "rev-parse", "HEAD^{tree}")
    commit = run_git(dest, "rev-parse", "HEAD")
    if tree != manifest["arm_trees"][arm]:
        raise SetupError(f"{arm} tree does not match manifest")
    if commit != manifest["arm_commits"][arm]:
        raise SetupError(f"{arm} commit does not match manifest")
    if run_git(dest, "rev-list", "--all", "--count") != "1":
        raise SetupError(f"{arm} fixture is not a single-commit repository")
    if run_git(dest, "remote") != "":
        raise SetupError(f"{arm} fixture unexpectedly has a remote")


def non_markdown_hashes(root: Path) -> dict[str, str]:
    result = {}
    for path in sorted(root.rglob("*")):
        if not path.is_file() or ".git" in path.relative_to(root).parts:
            continue
        rel = path.relative_to(root).as_posix()
        if rel.lower().endswith(".md"):
            continue
        result[rel] = digest(path)
    return result


def write_mapping(store: Path, prereg: dict) -> None:
    rng = random.SystemRandom()
    entries = prereg["execution"]["trials"]
    by_wave: dict[int, list[str]] = {}
    for entry in entries:
        by_wave.setdefault(entry["wave"], []).append(entry["id"])
    mapping: dict[str, str] = {}
    for wave in sorted(by_wave):
        ids = by_wave[wave]
        arms = ["minimal", "domain", "full"]
        if len(ids) != len(arms):
            raise SetupError("prereg wave does not contain three trials")
        rng.shuffle(arms)
        mapping.update(zip(ids, arms))
    replacements = [entry["id"] for entry in prereg["execution"]["replacement_pool"]]
    replacement_arms = ["minimal", "domain", "full"]
    rng.shuffle(replacement_arms)
    replacement_mapping = dict(zip(replacements, replacement_arms))
    p = store / "p"
    p.mkdir()
    (p / "mapping.json").write_text(json.dumps(mapping, indent=2) + "\n")
    (p / "replacements.json").write_text(
        json.dumps(replacement_mapping, indent=2) + "\n"
    )
    (p / "order.json").write_text(json.dumps(entries, indent=2) + "\n")
    (p / "replacement-order.json").write_text(
        json.dumps(prereg["execution"]["replacement_pool"], indent=2) + "\n"
    )


def copy_warm_target(source: Path, destination: Path) -> None:
    if not source.is_dir():
        raise SetupError("--warm-target must be a directory")
    destination.parent.mkdir(parents=True, exist_ok=True)
    result = subprocess.run(
        ["cp", "-c", "-R", str(source), str(destination)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    if result.returncode:
        shutil.copytree(source, destination)


def build(store: Path, repo: Path, warm_target: Path | None) -> None:
    prereg, manifest = verify_frozen(repo)
    verify_baseline(repo, manifest)
    temp = store.parent / f".{store.name}.setup-{secrets.token_hex(4)}"
    if temp.exists():
        raise SetupError("temporary setup path already exists")
    temp.mkdir(parents=True)
    try:
        f = temp / "f"
        f.mkdir()
        (f / "refs").mkdir()
        for name in FILES:
            shutil.copy2(HERE / name, f / name)
        base = temp / ".baseline"
        archive_baseline(repo, manifest["baseline"], base)
        for rel in MARKDOWN_REFS:
            source = base / rel
            target = f / "refs" / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, target)
        s = temp / "s"
        s.mkdir()
        for arm in ("full", "domain", "minimal"):
            build_arm(base, f, s / arm, arm, manifest)
        from_arm = non_markdown_hashes(s / "full")
        if non_markdown_hashes(s / "domain") != from_arm:
            raise SetupError("domain non-Markdown files differ from full")
        if non_markdown_hashes(s / "minimal") != from_arm:
            raise SetupError("minimal non-Markdown files differ from full")
        if (s / "full" / "AGENTS.md").read_bytes() != (HERE / "AGENTS.full.md").read_bytes():
            raise SetupError("full AGENTS.md does not match the frozen full file")
        if (s / "domain" / "AGENTS.md").read_bytes() != (HERE / "AGENTS.domain.md").read_bytes():
            raise SetupError("domain AGENTS.md does not match the frozen domain file")
        if (s / "minimal" / "AGENTS.md").read_bytes() != (HERE / "AGENTS.minimal.md").read_bytes():
            raise SetupError("minimal AGENTS.md does not match the frozen minimal file")
        shutil.rmtree(base)
        write_mapping(temp, prereg)
        wt = temp / "wt"
        if warm_target is not None:
            copy_warm_target(warm_target, wt)
        else:
            wt.mkdir()
        (temp / "c").mkdir()
        for directory in ("w", "t", "r", "res", "out/probes", "out/diffs", "out/judge-diffs"):
            (temp / directory).mkdir(parents=True, exist_ok=True)
        shutil.copy2(HERE / "harness.py", temp / "harness.py")
        (temp / "REPLAY.md").write_text(
            "# Replay fixture\n\n"
            "This store was reconstructed by `scripts/audit/ablation/setup.py`.\n"
            "No model trial was run by setup. `harness.py` is the historical frozen\n"
            "runner; running it starts model trials and is outside setup scope.\n\n"
            "Run from this store with a compatible baseline checkout:\n\n"
            "```sh\n"
            "CAELUM_REPO=/path/to/caelum python harness.py\n"
            "```\n"
        )
        if store.exists() or os.path.lexists(store):
            raise SetupError("output store appeared during setup")
        os.replace(temp, store)
    except Exception:
        shutil.rmtree(temp, ignore_errors=True)
        raise
    if digest(repo / "scripts/audit/prereg.json") != json.loads(
        (HERE / "checksums.json").read_text()
    )["prereg_sha256"]:
        raise SetupError("prereg.json changed during setup")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("store", type=Path, help="new, nonexistent external store")
    parser.add_argument("--repo", type=Path, default=DEFAULT_REPO, help="Caelum repository")
    parser.add_argument("--warm-target", type=Path, help="optional existing Cargo target to clone")
    args = parser.parse_args(argv)
    store = args.store.expanduser().resolve()
    repo = args.repo.expanduser().resolve()
    if os.path.lexists(store):
        print(f"setup: refusing existing output store: {store}", file=sys.stderr)
        return 2
    try:
        store.relative_to(repo)
    except ValueError:
        pass
    else:
        print("setup: output store must be outside the repository", file=sys.stderr)
        return 2
    if args.warm_target is not None:
        warm = args.warm_target.expanduser().resolve()
        try:
            warm.relative_to(store)
        except ValueError:
            pass
        else:
            print("setup: --warm-target must not be inside the output store", file=sys.stderr)
            return 2
    store.parent.mkdir(parents=True, exist_ok=True)
    try:
        build(store, repo, args.warm_target.expanduser().resolve() if args.warm_target else None)
    except (SetupError, OSError, subprocess.CalledProcessError, json.JSONDecodeError) as error:
        print(f"setup: {error}", file=sys.stderr)
        return 1
    print("setup: verified prereg, manifest, baseline tree and arm commits")
    print("setup: reconstructed f/, s/, p/, wt/, c/ and empty result folders")
    print("setup: no model trial was executed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
