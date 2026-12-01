import base64
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "runner", ROOT / "crates/caelum-core/src/remote/native/runner.py"
)
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


@contextmanager
def registered_service(moves=True, version=runner.VERSION):
    session = "/api/session/{sessionID}"
    create = {"properties": dict.fromkeys(["id", "parentID", "permissions", "location", "model", "agent"])}
    paths = {
        "/api/session": {"get": {}, "post": {"requestBody": {"content": {"application/json": {"schema": create}}}}},
        session: {"get": {}}, session + "/prompt": {"post": {}}, session + "/message": {"get": {}},
        "/api/event": {"get": {}},
    }
    if moves:
        paths[session + "/move"] = {"post": {}}
    replies = {
        "/api/info": {"version": version, "pid": os.getpid()},
        "/openapi.json": {"paths": paths}, "/api/session?limit=1": {"data": []},
    }
    reads = []

    class Service(BaseHTTPRequestHandler):
        def do_GET(self):
            reads.append(self.path)
            auth = "Basic " + base64.b64encode(b"opencode:fixture").decode()
            self.send_response(200 if self.headers.get("Authorization") == auth else 401)
            self.end_headers()
            self.wfile.write(json.dumps(replies[self.path]).encode())

        def log_message(self, *_):
            pass

    with HTTPServer(("127.0.0.1", 0), Service) as server, tempfile.TemporaryDirectory() as home:
        registration = Path(home) / "opencode/service.json"
        registration.parent.mkdir()
        registration.write_text(json.dumps({
            "pid": os.getpid(), "version": runner.VERSION, "password": "fixture",
            "url": f"http://127.0.0.1:{server.server_port}",
        }))
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            with patch.dict(os.environ, HOME=home, XDG_STATE_HOME=home), \
                 patch.object(runner, "release", return_value=runner.RELEASES["x86_64"]), \
                 patch.object(runner.subprocess, "run", side_effect=AssertionError("unexpected install/start")):
                yield reads
        finally:
            server.shutdown()
            thread.join()


class RunnerSetupTests(unittest.TestCase):
    def test_reopen_uses_live_service_even_without_local_install(self):
        with registered_service() as reads:
            runner.prepare()
            self.assertEqual(reads, ["/api/info", "/openapi.json", "/api/session?limit=1"])

    def test_stale_service_and_missing_move_fail_without_restarting(self):
        for options in [{"version": "1.19.6"}, {"moves": False}]:
            with self.subTest(options), registered_service(**options):
                with self.assertRaisesRegex(runner.SetupError, "Stop or repair"):
                    runner.prepare()

    def test_bad_download_preserves_previous_executable(self):
        def download(args, **_):
            args[args.index("--output") + 1].write_bytes(b"wrong release")

        with tempfile.TemporaryDirectory() as tmp, patch.object(runner.subprocess, "run", download):
            path = Path(tmp) / "opencode"
            path.write_bytes(b"previous")
            with self.assertRaisesRegex(runner.SetupError, "checksum mismatch"):
                runner.install(path, *runner.RELEASES["x86_64"])
            self.assertEqual(path.read_bytes(), b"previous")
