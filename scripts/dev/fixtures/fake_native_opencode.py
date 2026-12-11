#!/usr/bin/env python3
"""Minimal host-owned OpenCode 2.4.2 loopback service for the SSH smoke."""
import base64
import json
import os
from pathlib import Path
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

VERSION = "2.4.2"
PASSWORD = "fixture-secret"
SENTINEL = os.environ.get("CAELUM_OPENCODE_SENTINEL")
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
        "/api/session/{sessionID}": {"get": {}},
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
                    self.wfile.write(b": keepalive\n\n")
                    self.wfile.flush()
            except (BrokenPipeError, ConnectionResetError):
                return
        elif path == "/api/session":
            self.send_json({"data": [], "cursor": {"next": None}})
        elif path == "/api/form":
            directory = location(query)
            self.send_json({"location": {"directory": directory}, "data": []})
        elif path == "/api/permission/request":
            directory = location(query)
            self.send_json({"location": {"directory": directory}, "data": []})
        elif path == "/api/agent":
            self.send_json({"data": [
                {"id": "build", "name": "Build", "mode": "primary", "hidden": False},
            ]})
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


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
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
