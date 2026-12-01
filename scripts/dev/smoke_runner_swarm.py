"""Run a two-worker OpenCode swarm through Caelum's verified OpenSSH transport."""
import asyncio
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer

import asyncssh

from smoke_native_workspace import exercise
from smoke_opencode_swarm import Model


class RunnerModel(Model):
    def answer(self, request):
        messages = request["messages"]
        prompt = str(messages)
        if "Give exactly 2 distinct" in prompt:
            return {"content": json.dumps([{"title": role, "brief": "Check the fixture.", "acceptance": "Report the checked marker.", "depends_on": []} for role in ("Inspect", "Edit")])}
        if "Your assignment:" not in prompt:
            return {"content": "Runner smoke test"}
        writer = "Your assignment: Edit" in prompt
        results = [m for m in messages if m["role"] == "tool"]
        if not results:
            self.server.assignments.append(writer)
            end = time.monotonic() + 50
            while not writer and not self.server.release.exists():
                if time.monotonic() > end:
                    return {"content": "Timed out awaiting SSH reconnect"}
                time.sleep(.05)
        if writer and not results:
            name, args = "write", {"path": "checked.txt", "content": "Remote edit verified\n"}
        elif not results or writer and len(results) == 1:
            name, args = "read", {"path": "checked.txt" if writer else "README.md"}
        else:
            content = str(results[-1])
            marker = "Remote edit verified" if writer else "Example workspace"
            return {"content": f"ACCEPTED #{2 if writer else 1}.1: Fixture report: {marker}" if marker in content else "Check failed"}
        return {"tool_calls": [{"index": 0, "id": f"call_{name}", "type": "function",
                                "function": {"name": name, "arguments": json.dumps(args)}}]}


def main():
    binary = shutil.which("opencode")
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), RunnerModel) as server:
        home = Path(tmp).resolve()
        server.release = home / "reconnected"
        server.assignments = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        remote = {"PATH": os.environ["PATH"], "HOME": str(home), "FIXTURE_MODEL_KEY": "example"}
        remote.update({f"XDG_{k}_HOME": str(home / k.lower()) for k in ["CONFIG", "DATA", "STATE", "CACHE"]})
        config = home / "config/opencode"
        config.mkdir(parents=True)
        (config / "opencode.json").write_text(json.dumps({
            "model": "fixture/smoke",
            "permissions": [{"action": "edit", "resource": "*", "effect": "ask"}],
            "providers": {"fixture": {"env": ["FIXTURE_MODEL_KEY"], "package": "@opencode/ai/providers/openai-compatible",
                                      "settings": {"baseURL": f"http://127.0.0.1:{server.server_port}/v1"},
                                      "models": {"smoke": {"name": "Smoke"}}}},
            "policies": [{"action": "provider.use", "resource": "*", "effect": "deny"},
                         {"action": "provider.use", "resource": "fixture", "effect": "allow"}],
        }))
        project = home / "Runner's checkout"
        project.mkdir()
        def git(*args):
            subprocess.run(["git", *args], cwd=project, env=remote, check=True, stdout=subprocess.DEVNULL)
        git("init", "-b", "main")
        git("remote", "add", "origin", "https://github.com/example/project.git")
        (project / "README.md").write_text("Example workspace\n")
        git("add", ".")
        git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.org", "commit", "-m", "Fixture")
        login = asyncssh.generate_private_key("ssh-ed25519")
        login.write_private_key(home / "client")
        (home / "client").chmod(0o600)
        login.write_public_key(home / "client.pub")
        try:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                port = sock.getsockname()[1]
            subprocess.run([binary, "service", "set", "port", str(port)], cwd=home, env=remote, stdout=subprocess.DEVNULL, check=True)
            subprocess.run([binary, "service", "start"], cwd=home, env=remote, stdout=subprocess.DEVNULL, check=True)
            asyncio.run(exercise(home, project, remote, "runner_swarm_over_ssh"))
            assert sorted(server.assignments) == [False, True], "Replayed worker assignment"
        finally:
            subprocess.run([binary, "service", "stop"], cwd=home, env=remote, stdout=subprocess.DEVNULL)
            server.shutdown()


if __name__ == "__main__":
    main()
