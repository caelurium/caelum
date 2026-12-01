#!/usr/bin/env python3
"""Drive a real OpenCode service and Caelum runtime with fifty isolated loopback model turns."""
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Model(BaseHTTPRequestHandler):
    workers = set()
    ready = threading.Condition()

    def log_message(self, *args):
        pass

    def answer(self, request):
        messages = request.get("messages", [])
        prompt = str(messages)
        if "Give exactly 50 distinct" in prompt:
            return {"content": json.dumps([
                {"title": f"Component {i}", "brief": f"Inspect component {i}.", "acceptance": "Report the README heading or generated guide.", "depends_on": []}
                for i in range(50)
            ])}
        if "Write one explorer group report" in prompt:
            return {"content": "Group findings: the explorers checked the example README."}
        match = re.search(r"Your assignment: Component (\d+)", prompt)
        if not match:
            return {"content": "Example swarm"}
        slot = int(match[1])
        writer = slot >= 48
        if request.get("model") != ("writer" if writer else "reader"):
            return {"content": "Unexpected worker model"}
        results = [m["content"] for m in messages if m["role"] == "tool"]
        if results:
            if not writer and "Example workspace" not in str(results):
                return {"content": "Could not read the project README"}
            return {"content": f"ACCEPTED #{slot+1}.1: Fixture report: inspected the assignment."}
        with self.ready:
            self.workers.add(slot)
            self.ready.notify_all()
            if not self.ready.wait_for(lambda: len(self.workers) == 50, timeout=80):
                return {"content": "The 50 simultaneous model calls did not arrive"}
        name = "write" if writer else "read"
        if name not in [t["function"]["name"] for t in request.get("tools", [])]:
            return {"content": f"The worker does not have its {name} tool"}
        args = {"path": f"guide-{slot}.md", "content": f"Guide for component {slot}.\n"} if writer else {"path": "README.md"}
        return {"tool_calls": [{
            "index": 0, "id": f"call_{slot}", "type": "function",
            "function": {"name": name, "arguments": json.dumps(args)},
        }]}

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        message = {"role": "assistant", **self.answer(request)}
        finish = "tool_calls" if "tool_calls" in message else "stop"
        base = {"id": "chatcmpl-example", "created": 1, "model": request.get("model", "example")}
        if request.get("stream"):
            def chunk(delta, reason):
                choice = {"index": 0, "delta": delta, "finish_reason": reason}
                return "data: " + json.dumps({**base, "object": "chat.completion.chunk", "choices": [choice]}) + "\n\n"
            body = chunk(message, None) + chunk({}, finish) + "data: [DONE]\n\n"
            kind = "text/event-stream"
        else:
            choice = {"index": 0, "message": message, "finish_reason": finish}
            body = json.dumps({**base, "object": "chat.completion", "choices": [choice]})
            kind = "application/json"
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def main():
    binary = shutil.which("opencode")
    if not binary:
        raise SystemExit("OpenCode V2 must be on PATH")
    with tempfile.TemporaryDirectory() as root, ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        home = Path(root).resolve()
        config = {
            "$schema": "https://opencode.ai/config.json", "model": "fixture/planner",
            "providers": {"fixture": {"env": ["FIXTURE_MODEL_KEY"], "package": "@opencode/ai/providers/openai-compatible",
                                      "settings": {"baseURL": f"http://127.0.0.1:{server.server_port}/v1"},
                                      "models": {m: {"name": m} for m in ["planner", "reader", "writer"]}}},
            "policies": [{"action": "provider.use", "resource": "*", "effect": "deny"},
                         {"action": "provider.use", "resource": "fixture", "effect": "allow"}],
        }
        settings = home / "config" / "opencode"
        settings.mkdir(parents=True)
        (settings / "opencode.json").write_text(json.dumps(config))
        (settings / "agents").mkdir()
        (settings / "agents" / "explore.md").write_text(
            "---\ndescription: Read the example repository\nmode: subagent\nmodel: fixture/reader\n"
            "---\nReturn findings for your assignment.\n"
        )
        env = {"PATH": os.environ["PATH"], "HOME": root, "TMPDIR": os.environ.get("TMPDIR", root),
               "FIXTURE_MODEL_KEY": "example"}
        env.update({f"XDG_{name}_HOME": str(home / name.lower()) for name in ["CONFIG", "STATE", "CACHE", "DATA"]})
        wrapper = home / "opencode-fixture"
        command = shlex.join(["env", "-i", *(f"{k}={v}" for k, v in env.items()), binary])
        wrapper.write_text(f'#!/bin/sh\nexec {command} "$@"\n')
        wrapper.chmod(0o700)
        try:
            test_env = {**os.environ, "CAELUM_SWARM_SMOKE_SERVER": str(wrapper)}
            test_env.pop("OPENCODE_SERVER_PASSWORD", None)
            subprocess.run([
                "cargo", "test", "--locked", "-p", "caelum-core", "real_opencode_swarm_with_loopback_models",
                "--", "--ignored", "--nocapture",
            ], env=test_env, check=True)
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
