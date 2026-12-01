"""Prepare a Boat VM's user-local OpenCode service over checkout-verified SSH."""

import base64
import fcntl
import hashlib
import http.client
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import urlsplit


VERSION = "2.4.2"
RELEASES = {
    "x86_64": ("x64", "452912288f934d1771bd5bd0d8611ba3a6adc3db3ac3333c37facf373770ba66"),
    "aarch64": ("arm64", "bf8d18dde87224629341ff398e76c7c17216b9b406affc728b6c1a5c136abf93"),
}


class SetupError(Exception):
    pass


def release():
    if platform.system() != "Linux" or platform.machine() not in RELEASES:
        raise SetupError("This runner needs a Linux x86_64 or arm64 VM.")
    return RELEASES[platform.machine()]


def install(destination, arch, digest):
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        archive = Path(tmp) / "release.tar.gz"
        url = f"https://github.com/anomalyco/opencode/releases/download/v{VERSION}/opencode-linux-{arch}.tar.gz"
        try:
            subprocess.run(["curl", "--fail", "--silent", "--location", "--proto", "=https",
                            "--proto-redir", "=https", "--max-time", "90", "--max-filesize",
                            "160000000", "--output", archive, url], check=True)
        except (OSError, subprocess.CalledProcessError):
            raise SetupError("Could not download OpenCode. Check curl and GitHub access on the VM.")
        sha = hashlib.sha256()
        with archive.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                sha.update(chunk)
        if sha.hexdigest() != digest:
            raise SetupError("OpenCode release checksum mismatch; the download was not installed.")
        candidate = Path(tmp) / "opencode"
        with tarfile.open(archive, "r:gz") as tar:
            entry = tar.getmember("opencode")
            if not entry.isfile():
                raise SetupError("OpenCode release did not contain the expected executable.")
            with candidate.open("xb") as out, tar.extractfile(entry) as src:
                shutil.copyfileobj(src, out)
        candidate.chmod(0o700)
        if not compatible_cli(candidate):
            raise SetupError("The verified OpenCode executable cannot run on this VM image.")
        candidate.replace(destination)


def compatible_cli(path):
    if not path or not os.access(path, os.X_OK):
        return False
    try:
        result = subprocess.run([path, "--version"], stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, timeout=8)
        return result.returncode == 0 and result.stdout.strip() == f"opencode v{VERSION}".encode()
    except (OSError, subprocess.TimeoutExpired):
        return False


def check_schema(doc):
    paths = doc["paths"]
    create = paths["/api/session"]["post"]["requestBody"]["content"]["application/json"]["schema"]
    fields = {"id", "parentID", "permissions", "location", "model", "agent"}
    session = "/api/session/{sessionID}"
    operations = [("get", "/api/session"), ("get", session), ("post", session + "/move"),
                  ("post", session + "/prompt"), ("get", session + "/message"), ("get", "/api/event")]
    if not fields.issubset(create["properties"]) or not all(m in paths.get(p, {}) for m, p in operations):
        raise SetupError("The running OpenCode service lacks the required swarm session API.")


def verify(registration):
    if not registration.exists():
        return False
    try:
        record = json.loads(registration.read_bytes())
        pid = record["pid"]
        if type(pid) is not int or pid < 1:
            raise ValueError()
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        url = urlsplit(record["url"])
        if url.scheme != "http" or url.hostname not in ("127.0.0.1", "::1", "localhost") or not url.port:
            raise SetupError("OpenCode must register a loopback HTTP listener on this VM.")
        auth = base64.b64encode(("opencode:" + record["password"]).encode()).decode()

        def read(path):
            conn = http.client.HTTPConnection(url.hostname, url.port, timeout=5)
            try:
                conn.request("GET", path, headers={"Authorization": "Basic " + auth})
                response = conn.getresponse()
                if response.status != 200:
                    raise ValueError()
                return json.loads(response.read(8 * 1024 * 1024))
            finally:
                conn.close()

        info = read("/api/info")
        if info.get("pid") != pid or info.get("version") != VERSION or record.get("version") != VERSION:
            raise SetupError(f"OpenCode registration and live service must both identify v{VERSION}.")
        check_schema(read("/openapi.json"))
        if not isinstance(read("/api/session?limit=1").get("data"), list):
            raise ValueError()
        return True
    except (KeyError, ValueError, TypeError, OSError, http.client.HTTPException):
        raise SetupError("Could not verify the registered OpenCode service on this VM.")


def prepare():
    arch, digest = release()
    destination = Path.home() / ".local/lib/caelum/opencode" / VERSION / "opencode"
    destination.parent.mkdir(parents=True, exist_ok=True)
    registration = Path(os.getenv("XDG_STATE_HOME") or Path.home() / ".local/state") / "opencode/service.json"
    with (destination.parent / "setup.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SetupError("Another OpenCode runner setup is in progress.")
        try:
            if verify(registration):
                return
        except SetupError as stale:
            raise SetupError(f"{stale} Stop or repair that service on the VM before retrying.")
        binary = destination
        if not compatible_cli(binary):
            existing = shutil.which("opencode")
            if compatible_cli(existing):
                binary = existing
            else:
                install(destination, arch, digest)
        result = subprocess.run([binary, "service", "start"], timeout=30, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL)
        if result.returncode or not verify(registration):
            raise SetupError("OpenCode did not start a verified service. Check service status on the VM.")


if __name__ == "__main__":
    os.umask(0o077)
    try:
        prepare()
    except SetupError as error:
        sys.exit(str(error))
    except (OSError, tarfile.TarError, subprocess.TimeoutExpired):
        sys.exit("OpenCode setup failed. Check free disk space, VM permissions and service status.")
