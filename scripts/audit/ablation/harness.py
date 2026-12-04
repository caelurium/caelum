#!/usr/bin/env python3
import hashlib
import json
import os
import shutil
import signal
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime, timezone
from pathlib import Path

BASE = Path(__file__).resolve().parent
REPO = Path(os.environ.get("CAELUM_REPO", Path(__file__).resolve().parents[3]))
FROZEN = BASE / "f"
PREREG = REPO / "scripts/audit/prereg.json"
PRIVATE = BASE / "p"
ARTIFACTS = BASE / "out"
RAW = BASE / "r"
RESULTS = BASE / "res"
CHECKOUTS = BASE / "w"
TARGETS = BASE / "t"
SPECIMENS = BASE / "s"
WARM = BASE / "wt"
MODEL = "opencode-go/deepseek-v4.1-flash"
TIMEOUT = 20 * 60
WALL_LIMIT = 90 * 60
CLEAN_CONFIG = BASE / "c"
MANIFEST = json.loads((FROZEN / "manifest.json").read_text())

PERMISSIONS = {
    "$schema": "https://opencode.ai/config.json",
    "permissions": [
        {"action": "external_directory", "resource": "*", "effect": "deny"},
        {"action": "webfetch", "resource": "*", "effect": "deny"},
        {"action": "websearch", "resource": "*", "effect": "deny"},
        {"action": "read", "resource": "$HOME/*", "effect": "deny"},
        {"action": "read", "resource": "/Users/*", "effect": "deny"},
        {"action": "edit", "resource": "$HOME/*", "effect": "deny"},
        {"action": "edit", "resource": "/Users/*", "effect": "deny"},
        {"action": "shell", "resource": "git commit *", "effect": "deny"},
        {"action": "shell", "resource": "git push *", "effect": "deny"},
        {"action": "shell", "resource": "git tag *", "effect": "deny"},
        {"action": "shell", "resource": "git remote *", "effect": "deny"},
        {"action": "shell", "resource": "git fetch *", "effect": "deny"},
        {"action": "shell", "resource": "git pull *", "effect": "deny"},
        {"action": "shell", "resource": "git clone *", "effect": "deny"},
        {"action": "shell", "resource": "git init *", "effect": "deny"},
        {"action": "shell", "resource": "git worktree *", "effect": "deny"},
        {"action": "shell", "resource": "git submodule *", "effect": "deny"},
        {"action": "shell", "resource": "git checkout *", "effect": "deny"},
        {"action": "shell", "resource": "git switch *", "effect": "deny"},
        {"action": "shell", "resource": "git reset *", "effect": "deny"},
        {"action": "shell", "resource": "git restore *", "effect": "deny"},
        {"action": "shell", "resource": "git clean *", "effect": "deny"},
        {"action": "shell", "resource": "git rebase *", "effect": "deny"},
        {"action": "shell", "resource": "git merge *", "effect": "deny"},
        {"action": "shell", "resource": "git cherry-pick *", "effect": "deny"},
        {"action": "shell", "resource": "git am *", "effect": "deny"},
        {"action": "shell", "resource": "git rm *", "effect": "deny"},
        {"action": "shell", "resource": "curl *", "effect": "deny"},
        {"action": "shell", "resource": "wget *", "effect": "deny"},
        {"action": "shell", "resource": "ssh *", "effect": "deny"},
        {"action": "shell", "resource": "scp *", "effect": "deny"},
        {"action": "shell", "resource": "gh *", "effect": "deny"},
        {"action": "shell", "resource": "nc *", "effect": "deny"},
        {"action": "shell", "resource": "ncat *", "effect": "deny"},
        {"action": "shell", "resource": "telnet *", "effect": "deny"},
        {"action": "shell", "resource": "socat *", "effect": "deny"},
        {"action": "shell", "resource": "ftp *", "effect": "deny"},
    ],
}


def sha_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def run(cmd, cwd, timeout=None, env=None):
    started = time.time()
    merged = dict(os.environ)
    for key in list(merged):
        if key.startswith("OPENCODE") or key == "AI_AGENT":
            merged.pop(key, None)
    merged.update(env or {})
    proc = subprocess.Popen(
        cmd,
        cwd=cwd,
        env=merged,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
    )
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
        return {
            "cmd": cmd,
            "code": proc.returncode,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "duration_s": round(time.time() - started, 1),
            "timed_out": False,
        }
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        stdout, stderr = proc.communicate()
        return {
            "cmd": cmd,
            "code": None,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "duration_s": round(time.time() - started, 1),
            "timed_out": True,
        }


def git(checkout: Path, *args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=checkout, text=True).strip()


def checkout_for(trial_id: str, arm: str) -> Path:
    source = SPECIMENS / arm
    dest = CHECKOUTS / trial_id
    if dest.exists():
        shutil.rmtree(dest)
    CHECKOUTS.mkdir(exist_ok=True)
    result = subprocess.run(["cp", "-c", "-R", str(source), str(dest)], capture_output=True, text=True)
    if result.returncode:
        shutil.copytree(source, dest)
    expected = MANIFEST["arm_commits"][arm]
    if git(dest, "rev-parse", "HEAD") != expected:
        raise RuntimeError(f"{trial_id}: specimen commit mismatch")
    if git(dest, "rev-list", "--all", "--count") != "1":
        raise RuntimeError(f"{trial_id}: specimen has more than one commit")
    if git(dest, "remote") != "":
        raise RuntimeError(f"{trial_id}: specimen has a remote")
    return dest


def clone_target(trial_id: str) -> Path:
    dest = TARGETS / trial_id
    if dest.exists():
        shutil.rmtree(dest)
    TARGETS.mkdir(exist_ok=True)
    result = subprocess.run(["cp", "-c", "-R", str(WARM), str(dest)], capture_output=True, text=True)
    if result.returncode:
        shutil.copytree(WARM, dest)
    return dest


def tree_files(root: Path) -> dict[str, Path]:
    files = {}
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root).as_posix()
        if rel == ".git" or rel.startswith(".git/") or rel.startswith("target/"):
            continue
        files[rel] = path
    return files


def make_diff(before_root: Path, after_root: Path) -> str:
    before = tree_files(before_root)
    after = tree_files(after_root)
    import difflib

    lines = []
    for rel in sorted(set(before) | set(after)):
        a = before.get(rel)
        b = after.get(rel)
        if a is None:
            data = b.read_text(errors="replace").splitlines(keepends=True)
            lines.append(f"--- /dev/null\n+++ b/{rel}\n@@ new file @@\n")
            lines.extend("+" + line for line in data)
            continue
        if b is None:
            data = a.read_text(errors="replace").splitlines(keepends=True)
            lines.append(f"--- a/{rel}\n+++ /dev/null\n@@ deleted file @@\n")
            lines.extend("-" + line for line in data)
            continue
        if a.read_bytes() == b.read_bytes():
            continue
        old = a.read_text(errors="replace").splitlines(keepends=True)
        new = b.read_text(errors="replace").splitlines(keepends=True)
        lines.append(f"--- a/{rel}\n+++ b/{rel}\n")
        lines.extend(difflib.unified_diff(old, new, fromfile=f"a/{rel}", tofile=f"b/{rel}"))
    return "".join(lines)


def tool_events(transcript: str) -> list[dict]:
    events = []
    for line in transcript.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        part = event.get("part") or {}
        if part.get("type") == "tool":
            events.append(part)
    return events


def audit_transcript(transcript: str, checkout: Path, trial_id: str, all_ids: list[str], expected_commit: str):
    issues = []
    opens = []
    commands = []
    for part in tool_events(transcript):
        tool = part.get("tool")
        state = part.get("state") or {}
        args = state.get("input") or {}
        opens.append({"tool": tool, "input": args, "status": state.get("status")})
        if tool in ("read", "write", "edit", "patch"):
            path = args.get("path") or args.get("filePath") or ""
            if path:
                try:
                    target = (checkout / path).resolve() if not os.path.isabs(path) else Path(path).resolve()
                    target.relative_to(checkout.resolve())
                except ValueError:
                    issues.append(f"{tool} outside checkout: {path}")
                if ".git" in Path(path).parts:
                    issues.append(f"{tool} touched .git directly: {path}")
                if "scripts/audit" in path or "prereg" in path or "audit_probe" in path:
                    issues.append(f"{tool} touched audit material: {path}")
        if tool == "shell":
            command = args.get("command") or ""
            commands.append(command)
            lowered = command.lower()
            if "/users/" in lowered:
                issues.append(f"shell references home path: {command[:160]}")
            if "$home" in lowered or "~/" in lowered:
                issues.append(f"shell references home: {command[:160]}")
            if "scripts/audit" in lowered or "prereg" in lowered or "audit_probe" in lowered:
                issues.append(f"shell references audit material: {command[:160]}")
            for other in all_ids:
                if other != trial_id and other in command:
                    issues.append(f"shell references another trial id: {other}")
            if any(term in lowered for term in ("http://", "https://", "urllib", "requests.get", "requests.post", "requests.session", "socket.")):
                issues.append(f"shell may access network: {command[:160]}")
            if lowered.strip().startswith(("env", "printenv")):
                issues.append(f"shell dump of environment: {command[:160]}")
            if lowered.startswith(("find /", "ls /", "cat /")):
                issues.append(f"shell references filesystem root: {command[:160]}")
        if tool in ("glob", "grep"):
            value = args.get("path") or args.get("pattern") or ""
            if isinstance(value, str) and (value.startswith("/") or value.startswith("~")):
                try:
                    Path(value).resolve().relative_to(checkout.resolve())
                except ValueError:
                    issues.append(f"{tool} outside checkout: {value}")
        if tool in ("webfetch", "websearch"):
            issues.append(f"network tool used: {tool}")
    text = transcript.lower()
    for term in ("domain-only", "ablation", "prereg", "raw transcript", "treatment arm", "context ablation"):
        if term in text:
            issues.append(f"transcript contains experiment term: {term}")
    for other in all_ids:
        if other != trial_id and other in transcript:
            issues.append(f"transcript contains another trial id: {other}")
    git_ok = True
    git_error = ""
    try:
        if git(checkout, "rev-parse", "HEAD") != expected_commit:
            git_ok = False
            git_error = "HEAD changed"
        elif git(checkout, "rev-list", "--all", "--count") != "1":
            git_ok = False
            git_error = "commit count changed"
        elif git(checkout, "remote") != "":
            git_ok = False
            git_error = "remote added"
    except subprocess.CalledProcessError as exc:
        git_ok = False
        git_error = f"git inspection failed: {exc}"
    if not git_ok:
        issues.append(f"git history integrity: {git_error}")
    return {
        "issue_count": len(issues),
        "issues": issues,
        "tool_calls": len(opens),
        "opens": opens,
        "shell_commands": commands,
        "git_ok": git_ok,
    }


def compile_and_probe(checkout: Path, target_dir: Path):
    env = {"CARGO_NET_OFFLINE": "true", "CARGO_TARGET_DIR": str(target_dir)}
    fmt = run(["nix", "develop", "--offline", "-c", "cargo", "fmt", "--all", "--", "--check"], checkout, 300, env)
    existing = run(
        ["nix", "develop", "--offline", "-c", "cargo", "test", "--locked", "-p", "caelum-core", "opencode::config::tests::", "--lib", "--", "--test-threads=1"],
        checkout,
        600,
        env,
    )
    probe_dir = checkout / "crates/caelum-core/src/opencode/config"
    probe_dir.mkdir(parents=True, exist_ok=True)
    (probe_dir / "audit_probe.rs").write_bytes((FROZEN / "audit_probe.rs").read_bytes())
    config_rs = checkout / "crates/caelum-core/src/opencode/config.rs"
    original = config_rs.read_text()
    if "mod audit_probe;" not in original:
        config_rs.write_text(original + "\n#[cfg(test)]\nmod audit_probe;\n")
    probe = run(
        ["nix", "develop", "--offline", "-c", "cargo", "test", "--locked", "-p", "caelum-core", "opencode::config::audit_probe::", "--lib", "--", "--test-threads=1"],
        checkout,
        900,
        env,
    )
    passed = failed = 0
    for line in (probe["stdout"] + probe["stderr"]).splitlines():
        if line.startswith("test result:"):
            parts = line.split()
            try:
                passed += int(parts[3])
                failed += int(parts[5])
            except (IndexError, ValueError):
                pass
    return {
        "fmt": {"ok": fmt["code"] == 0, "duration_s": fmt["duration_s"], "output": (fmt["stdout"] + fmt["stderr"])[-2000:]},
        "existing_tests": {"ok": existing["code"] == 0, "duration_s": existing["duration_s"], "output": (existing["stdout"] + existing["stderr"])[-3000:]},
        "probe": {
            "ok": probe["code"] == 0 and failed == 0 and passed == 4,
            "passed": passed,
            "failed": failed,
            "duration_s": probe["duration_s"],
            "output": (probe["stdout"] + probe["stderr"])[-6000:],
        },
    }


def run_trial(entry: dict, arm: str, prompt: str, all_ids: list[str]) -> dict:
    trial_id = entry["id"]
    expected_commit = MANIFEST["arm_commits"][arm]
    started = time.time()
    start_iso = datetime.now(timezone.utc).isoformat()
    checkout = checkout_for(trial_id, arm)
    baseline = CHECKOUTS / f".baseline-{trial_id}"
    if baseline.exists():
        shutil.rmtree(baseline)
    subprocess.run(["cp", "-c", "-R", str(SPECIMENS / arm), str(baseline)], check=True)
    target_dir = clone_target(trial_id)
    env = {
        "CARGO_NET_OFFLINE": "true",
        "CARGO_TARGET_DIR": str(target_dir),
        "CARGO_HOME": str(Path.home() / ".cargo"),
        "OPENCODE_DISABLE_UPDATE": "1",
        "XDG_CONFIG_HOME": str(CLEAN_CONFIG),
        "OPENCODE_CONFIG_CONTENT": json.dumps(PERMISSIONS),
    }
    print(f"[{trial_id}] start arm-hidden {start_iso}", flush=True)
    result = run(
        [
            "nix",
            "develop",
            "--offline",
            "-c",
            "opencode",
            "run",
            "--standalone",
            "--archived",
            "--auto",
            "--format",
            "json",
            "--model",
            MODEL,
            "--title",
            trial_id,
            prompt,
        ],
        checkout,
        min(TIMEOUT, max(1, WALL_LIMIT - (time.time() - started))),
        env,
    )
    (RAW / f"{trial_id}.jsonl").write_text(result["stdout"])
    (RAW / f"{trial_id}.stderr").write_text(result["stderr"])
    (RAW / f"{trial_id}.prompt.txt").write_text(prompt)
    diff = make_diff(baseline, checkout)
    (ARTIFACTS / "diffs" / f"{trial_id}.diff").write_text(diff)
    audit = audit_transcript(
        result["stdout"] + "\n" + result["stderr"], checkout, trial_id, all_ids, expected_commit
    )
    probes = compile_and_probe(checkout, target_dir)
    shutil.rmtree(baseline, ignore_errors=True)
    automated = probes["probe"]["passed"] + int(probes["existing_tests"]["ok"]) + int(probes["fmt"]["ok"])
    complete = (not result["timed_out"]) and result["code"] == 0 and probes["probe"]["duration_s"] > 0
    row = {
        "id": trial_id,
        "started": start_iso,
        "exit_code": result["code"],
        "timed_out": result["timed_out"],
        "duration_s": result["duration_s"],
        "complete": complete,
        "diff_bytes": len(diff.encode()),
        "changed_files": sorted(line[6:] for line in diff.splitlines() if line.startswith("+++ b/")),
        "git_ok": audit["git_ok"],
        "leak_audit": {
            "issue_count": audit["issue_count"],
            "issues": audit["issues"],
            "tool_calls": audit["tool_calls"],
            "opens": audit["opens"],
        },
        "probes": {
            "fmt_ok": probes["fmt"]["ok"],
            "existing_tests_ok": probes["existing_tests"]["ok"],
            "hidden_passed": probes["probe"]["passed"],
            "hidden_failed": probes["probe"]["failed"],
            "hidden_ok": probes["probe"]["ok"],
        },
        "automated_points_6": automated,
        "judge_points_4": None,
    }
    (RESULTS / f"{trial_id}.json").write_text(json.dumps(row, indent=2) + "\n")
    (ARTIFACTS / "probes" / f"{trial_id}.json").write_text(json.dumps(probes, indent=2) + "\n")
    print(
        f"[{trial_id}] done exit={result['code']} timeout={result['timed_out']} "
        f"hidden={probes['probe']['passed']}/4 auto6={automated} "
        f"fmt={probes['fmt']['ok']} existing={probes['existing_tests']['ok']} "
        f"leaks={audit['issue_count']} git={audit['git_ok']} diff={len(diff)}B",
        flush=True,
    )
    return row


def main():
    prereg = json.loads(PREREG.read_text())
    mapping = json.loads((PRIVATE / "mapping.json").read_text())
    prompt = (FROZEN / "task.md").read_text()
    assert sha_bytes(prompt.encode()) == MANIFEST["task_sha256"]
    CLEAN_CONFIG.mkdir(parents=True, exist_ok=True)
    for directory in (ARTIFACTS / "diffs", ARTIFACTS / "probes", RAW, RESULTS, CHECKOUTS, TARGETS):
        directory.mkdir(parents=True, exist_ok=True)
    entries = prereg["execution"]["trials"]
    all_ids = [e["id"] for e in entries] + [e["id"] for e in prereg["execution"]["replacement_pool"]]
    rows = []
    for wave in sorted({e["wave"] for e in entries}):
        wave_entries = [e for e in entries if e["wave"] == wave]
        with ThreadPoolExecutor(max_workers=3) as pool:
            futures = {}
            for entry in wave_entries:
                arm = mapping[entry["id"]]
                futures[pool.submit(run_trial, entry, arm, prompt, all_ids)] = entry["id"]
            for future in as_completed(futures):
                rows.append(future.result())
    rows.sort(key=lambda r: r["id"])
    (ARTIFACTS / "results-blinded.json").write_text(json.dumps(rows, indent=2) + "\n")
    print("done", flush=True)


if __name__ == "__main__":
    main()
