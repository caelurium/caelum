#!/usr/bin/env python3
import json
import os
import sys
from http.server import ThreadingHTTPServer
from pathlib import Path

from handler import Handler

assert sys.argv[1:] == ["serve", "--service", "--hostname", "127.0.0.1"]
assert os.getpgrp() == os.getpid()
with open(os.devnull) as null:
    assert all(os.path.sameopenfile(fd, null.fileno()) for fd in range(3))

state = Path(os.environ["XDG_STATE_HOME"]) / "opencode"
assert Path.cwd() == state.resolve()
ThreadingHTTPServer.request_queue_size = 32
server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
record = {
    "url": f"http://127.0.0.1:{server.server_port}",
    "pid": os.getpid(),
    "version": "2.6.7",
    "password": "fake-secret",
}
tmp = state / f"service.{os.getpid()}.tmp"
with open(tmp, "x") as file:
    os.fchmod(file.fileno(), 0o600)
    json.dump(record, file)
os.replace(tmp, state / "service.json")
server.serve_forever()
