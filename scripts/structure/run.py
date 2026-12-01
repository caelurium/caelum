#!/usr/bin/env python3
"""Run the pinned rust-structure checker, fetching it into the user cache when absent."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import urllib.request

VERSION = "v1.0.0"
REVISION = "6cd2a95ced321cb97b11275f637fe0adf9046eb1"
FILES = {
    "check.py": "f3cb7a4c0f990555dccf0bb6ba3a772c74dcdf510a0ea809b5078b9f94db2d4d",
    "rust.py": "61872d23f16f5967241bfdc1a18a8a33a1298fe0161c634d2bb98b80726f0ed8",
}
SOURCE = f"https://raw.githubusercontent.com/caelurium/rust-structure/{REVISION}/scripts"


def cache_directory() -> Path:
    cache = os.environ.get("XDG_CACHE_HOME")
    base = Path(cache) if cache else Path.home() / ".cache"
    return base / "caelum" / "rust-structure" / REVISION


def ensure_file(scripts: Path, name: str, digest: str) -> None:
    target = scripts / name
    if target.is_file() and hashlib.sha256(target.read_bytes()).hexdigest() == digest:
        return
    with urllib.request.urlopen(f"{SOURCE}/{name}", timeout=60) as response:
        content = response.read()
    actual = hashlib.sha256(content).hexdigest()
    if actual != digest:
        raise RuntimeError(f"{name} checksum mismatch: expected {digest}, got {actual}")
    scripts.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=scripts, delete=False) as temporary:
        temporary.write(content)
    os.replace(temporary.name, target)


def main(argv: list[str]) -> int:
    scripts = cache_directory()
    try:
        missing = [name for name in FILES if not (scripts / name).is_file()]
        if missing:
            print(f"Fetching rust-structure {VERSION}", file=sys.stderr)
        for name, digest in FILES.items():
            ensure_file(scripts, name, digest)
    except (OSError, RuntimeError) as error:
        print(f"structure: {error}", file=sys.stderr)
        return 1
    return subprocess.run([sys.executable, str(scripts / "check.py"), *argv]).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
