#!/usr/bin/env python3
"""Host-owned OpenCode v2 service, independent of the Boat release pin."""
import base64
import json
import os
from pathlib import Path
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

VERSION = "2.5.1"
PASSWORD = "fixture-secret"
SENTINEL = os.environ.get("CAELUM_OPENCODE_SENTINEL")
CONFIG_DIR = Path.home() / "runner-config"
OPENAPI = {
    "paths": {
        "/api/session": {
            "get": {},
            "post": {
                "requestBody": {
                    "content": {
                        "application/json": {
                            "schema": {
                                "properties": {
                                    "id": {},
                                    "parentID": {},
                                    "permissions": {},
                                    "location": {},
                                    "model": {},
                                    "agent": {},
                                }
                            }
                        }
                    }
                }
            },
        },
        "/api/session/active": {"get": {}},
        "/api/session/{sessionID}": {"get": {}, "patch": {}, "delete": {}},
        "/api/session/{sessionID}/move": {"post": {}},
        "/api/session/{sessionID}/prompt": {"post": {}},
        "/api/session/{sessionID}/message": {"get": {}},
        "/api/event": {"get": {}},
    }
}


def location(query):
    return query.get("location[directory]", [""])[0]


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def authorized(self):
        expected = "Basic " + base64.b64encode(
            ("opencode:" + PASSWORD).encode()).decode()
        if self.headers.get("Authorization") == expected:
            return True
        self.send_error(401)
        return False

    def send_json(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if not self.authorized():
            return
        url = urlsplit(self.path)
        path = url.path
        query = parse_qs(url.query)
        if path == "/api/info":
            self.send_json({"pid": os.getpid(), "version": VERSION})
        elif path == "/openapi.json":
            self.send_json(OPENAPI)
        elif path == "/api/config":
            self.send_json([{"type": "directory", "path": str(CONFIG_DIR)}]
                           if CONFIG_DIR.is_dir() else [])
        elif path == "/api/experimental/media/" + "a" * 64:
            self.send_response(200)
            self.send_header("Content-Type", "image/gif")
            self.end_headers()
            self.wfile.write(base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw=="))
        elif path == "/api/event":
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.end_headers()
            self.wfile.write(b'data: {"type":"server.connected","data":{}}\n\n')
            self.wfile.flush()
            try:
                while True:
                    time.sleep(0.2)
                    move = Path.home() / "move-session"
                    session = self.server.sessions.get("/api/session/ses_ssh")
                    if session and move.exists():
                        directory = move.read_text()
                        move.unlink()
                        session["location"] = {"directory": directory}
                        event = {"type": "session.moved", "location": session["location"],
                                 "data": {"sessionID": session["id"], "location": session["location"]}}
                        self.wfile.write(b"data: " + json.dumps(event).encode() + b"\n\n")
                    self.wfile.write(b": keepalive\n\n")
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                return
        elif path == "/api/session":
            archived = query.get("archived") == ["true"]
            sessions = [
                s for s in self.server.sessions.values()
                if ("archived" in s["time"]) == archived
                and query.get("directory") == [s["location"]["directory"]]
            ]
            self.send_json({"data": sessions, "cursor": {"next": None}})
        elif path == "/api/session/active":
            self.send_json({"data": {"ses_external": {"type": "running"}}})
        elif path == "/api/session/ses_external":
            self.send_json({"data": {
                "id": "ses_external", "title": "External turn",
                "location": {"directory": str(Path.home() / "Remote only")},
            }})
        elif path == "/api/session/ses_external/message":
            self.send_json({"data": [{"id": "msg_external", "type": "user", "text": "Review"}]})
        elif path == "/api/session/ses_ssh/message":
            self.send_json({"data": [{"type": "user", "id": "msg_1", "text": "before move"}]})
        elif path in self.server.sessions:
            self.send_json({"data": self.server.sessions[path]})
        elif path == "/api/form":
            directory = location(query)
            self.send_json({"location": {"directory": directory}, "data": []})
        elif path == "/api/permission/request":
            directory = location(query)
            self.send_json({"location": {"directory": directory}, "data": []})
        elif path == "/api/agent":
            agents = [
                {"id": "build", "name": "Build", "mode": "primary", "hidden": False},
            ]
            for name, settings in self.server.agents.items():
                agents.append({"id": name, "name": name, "mode": settings["mode"]})
            self.send_json({"data": agents})
        elif path == "/api/provider":
            self.send_json({"data": [{"id": "local", "name": "Local"}]})
        elif path == "/api/model/default":
            self.send_json({"data": {"providerID": "local", "id": "fixture"}})
        elif path == "/api/model":
            self.send_json({"data": [{
                "id": "fixture",
                "providerID": "local",
                "name": "Fixture model",
                "enabled": True,
                "limit": {"context": 100000},
            }]})
        elif path == "/api/credential":
            if SENTINEL:
                Path(SENTINEL).write_text("local credential was read\n")
            self.send_error(404)
        else:
            self.send_error(404)

    def do_POST(self):
        if not self.authorized():
            return
        if urlsplit(self.path).path == "/api/location/reload":
            config = json.loads((CONFIG_DIR / "opencode.json").read_text())
            self.server.agents = config.get("agents", {})
            return self.send_json({"data": True})
        if self.path != "/api/session":
            return self.send_error(404)
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        session = {"id": "ses_ssh", "location": body["location"], "time": {}}
        self.server.sessions[f"/api/session/{session['id']}"] = session
        self.send_json({"data": session})

    def do_PATCH(self):
        if not self.authorized():
            return
        session = self.server.sessions.get(self.path)
        if not session:
            return self.send_error(404)
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        session["time"] = {"archived": 1} if body["archived"] else {}
        self.send_json({"data": session})

    def do_DELETE(self):
        if not self.authorized():
            return
        if self.server.sessions.pop(self.path, None) is None:
            return self.send_error(404)
        self.send_json({"data": True})


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.sessions = {}
    server.agents = {}
    directory = Path(os.environ["XDG_STATE_HOME"]) / "opencode"
    directory.mkdir(parents=True, exist_ok=True)
    os.chmod(directory, 0o700)
    registration = directory / "service.json"
    url = f"http://127.0.0.1:{server.server_port}"
    registration.write_text(json.dumps({
        "pid": os.getpid(),
        "version": VERSION,
        "url": url,
        "password": PASSWORD,
    }))
    os.chmod(registration, 0o600)
    print(url, flush=True)
    server.serve_forever()
