"""Drive a local OpenCode orchestrator and two independent remote OpenCode services."""
import asyncio
from contextlib import AsyncExitStack
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import socket
import subprocess
import tempfile
import threading

import asyncssh
from smoke_native_workspace import ROOT, ssh_endpoint
from smoke_opencode_swarm import Model


class PoolModel(Model):
    def answer(self, request):
        messages = request["messages"]
        prompt = str(messages)
        if "Give exactly 4 distinct" in prompt:
            assert self.path.startswith("/lead/")
            self.server.plans += 1
            return {"content": json.dumps([
                {"title": "Read A", "depends_on": [], "acceptance": "Report the README heading.", "brief": "Read the README first heading. Include the line HANDOFF #4: README.md:1 verified in your final report."},
                {"title": "Read B", "depends_on": [], "acceptance": "Report the README heading.", "brief": "Report the README first heading without sending a handoff."},
                *[{"title": f"Write {n}", "depends_on": [2] if n == "A" else [], "acceptance": f"Verify the marker CHECKED-{n}.", "brief": f"In your current directory only, write pool-{n}.txt containing the single line CHECKED-{n}. Verify with grep -Fx CHECKED-{n} pool-{n}.txt and report. Leave it uncommitted. If you later receive a finding reply exactly POOL-RECEIVED without changing files."}
                  for n in ("A", "B")],
            ])}
        match = re.search(r"Your assignment: (Read|Write) ([AB])", prompt)
        if not match:
            return {"content": "Example orchestrator"}
        role, node = match.groups()
        assert self.path.startswith(f"/{node}/"), "Worker used another service's credentials/model"
        if "Finding from worker #01 for your assignment" in str(messages[-1]) or (
            "Finding from worker #01 for your assignment" in prompt and role == "Write"
        ):
            assert node == "B"
            self.server.receipts += 1
            return {"content": "POOL-RECEIVED"}
        results = [m for m in messages if m["role"] == "tool"]
        if not results:
            with self.ready:
                self.server.started.append((role, node))
                self.ready.notify_all()
                if (role, node) == ("Write", "A"):
                    assert "#2.1 Read B: README.md:1 Pool demo" in prompt
                if (role, node) == ("Read", "A"):
                    assert self.ready.wait_for(lambda: ("Write", "A") in self.server.started, timeout=45)
        if role == "Read":
            if results:
                assert "Pool demo" in str(results[-1])
                return {"content": "ACCEPTED #1.1: README.md:1 Pool demo\nHANDOFF #4: README.md:1 verified" if node == "A" else "ACCEPTED #2.1: README.md:1 Pool demo"}
            name, args = "read", {"path": "README.md"}
        elif not results:
            name, args = "write", {"path": f"pool-{node}.txt", "content": f"CHECKED-{node}\n"}
        elif len(results) == 1:
            name, args = "read", {"path": f"pool-{node}.txt"}
        else:
            return {"content": f"ACCEPTED #{3 if node == 'A' else 4}.1: Checked pool-{node}.txt" if f"CHECKED-{node}" in str(results[-1]) else "Check failed"}
        return {"tool_calls": [{"index": 0, "id": f"call_{name}", "type": "function",
                                 "function": {"name": name, "arguments": json.dumps(args)}}]}


def isolated(home, name, server, binary):
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "POOL_MODEL_KEY": "fixture"}
    env.update({f"XDG_{k}_HOME": str(home / k.lower()) for k in ("CONFIG", "DATA", "STATE", "CACHE")})
    config = home / "config/opencode"
    config.mkdir(parents=True)
    model = "planner" if name == "lead" else "worker"
    (config / "opencode.json").write_text(json.dumps({
        "model": f"fixture/{model}",
        "providers": {"fixture": {"package": "@opencode/ai/providers/openai-compatible", "env": ["POOL_MODEL_KEY"],
                                  "settings": {"baseURL": f"http://127.0.0.1:{server.server_port}/{name}/v1"},
                                  "models": {model: {"name": model}}}},
        "policies": [{"action": "provider.use", "resource": "*", "effect": "deny"},
                     {"action": "provider.use", "resource": "fixture", "effect": "allow"}],
    }))
    if name == "lead":
        wrapper = home / "opencode"
        wrapper.write_text('#!/bin/sh\nexec ' + shlex.join(["env", "-i", *(f"{k}={v}" for k, v in env.items()), binary]) + ' "$@"\n')
        wrapper.chmod(0o700)
    return env


async def exercise(base, server):
    binary = shutil.which("opencode")
    if not binary:
        raise RuntimeError("OpenCode 2.4.2 is required")
    lead = base / "lead"
    local = isolated(lead, "lead", server, binary)
    live = bool(os.environ.get("CAELUM_POOL_BOAT_A"))
    project = ROOT if live else lead / "project"
    async with AsyncExitStack() as stack:
        if not live:
            project.mkdir()
            def git(*args):
                subprocess.run(["git", "-C", str(project), *args], env=local, check=True, stdout=subprocess.DEVNULL)
            git("init", "-b", "main")
            (project / "README.md").write_text("# Pool demo\n")
            git("add", ".")
            git("-c", "user.name=Demo", "-c", "user.email=demo@example.org", "commit", "-m", "Base")
            origin = "git@github.com:example/project.git"
            git("remote", "add", "origin", origin)
            for node in ("A", "B"):
                home = base / node
                env = isolated(home, node, server, binary)
                subprocess.run(["git", "clone", "-q", str(project), str(home / "project")], check=True)
                subprocess.run(["git", "-C", str(home / "project"), "remote", "set-url", "origin", origin], check=True)
                env["GIT_SSH_COMMAND"] = shlex.quote(str(home / "git-origin"))
                env["GIT_SSH_VARIANT"] = "ssh"
                upload = home / "git-origin"
                upload.write_text("#!/bin/sh\nexec git upload-pack " + shlex.quote(str(project)) + "\n")
                upload.chmod(0o700)
                key = asyncssh.generate_private_key("ssh-ed25519")
                key.write_private_key(home / "client")
                (home / "client").chmod(0o600)
                key.write_public_key(home / "client.pub")
                with socket.socket() as sock:
                    sock.bind(("127.0.0.1", 0))
                    port = sock.getsockname()[1]
                for args in (["set", "port", str(port)], ["start"]):
                    subprocess.run([binary, "service", *args], cwd=home, env=env, check=True, stdout=subprocess.DEVNULL)
                stack.callback(subprocess.run, [binary, "service", "stop"], cwd=home, env=env, stdout=subprocess.DEVNULL)
                await stack.enter_async_context(ssh_endpoint(home, env))
        test = await asyncio.create_subprocess_exec("cargo", "test", "--locked", "-p", "caelum-core",
            "two_runner_pool_with_local_lead", "--", "--ignored", "--nocapture", cwd=ROOT,
            env={**os.environ, "CAELUM_POOL_FIXTURE": str(base), "CAELUM_POOL_LEAD": str(project)})
        if await test.wait():
            raise RuntimeError("Swarm pool smoke failed")
        assert server.plans == 1
        if not live:
            assert sorted(server.started) == [(role, node) for role in ("Read", "Write") for node in ("A", "B")]
            assert server.receipts == 1, "Remote handoff replayed"


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), PoolModel) as server:
        server.plans, server.receipts, server.started = 0, 0, []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            asyncio.run(exercise(Path(tmp).resolve(), server))
        finally:
            server.shutdown()
