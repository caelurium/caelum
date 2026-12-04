#!/usr/bin/env python3
"""Repository contracts that complement the shared rust-structure checker."""
import argparse
from collections import defaultdict, deque
from pathlib import Path
import sys
import tomllib

FORBIDDEN_CORE_PACKAGES = {"caelum-desktop", "rune", "rune-kit", "wgpu", "winit"}


def forbidden(name):
    return name in FORBIDDEN_CORE_PACKAGES or name.startswith(("rune-", "rune_"))


def dependency_identity(dependency):
    parts = dependency.split(maxsplit=2)
    name = parts[0]
    version = parts[1] if len(parts) > 1 else None
    source = parts[2] if len(parts) > 2 else None
    if source is not None:
        if not (source.startswith("(") and source.endswith(")")):
            raise ValueError(f"invalid dependency source qualifier: {dependency!r}")
        source = source[1:-1]
    return name, version, source


class Lockfile:
    def __init__(self, lock):
        self.packages = {}
        self.by_name = defaultdict(list)
        self.by_version = defaultdict(list)
        for package in lock.get("package", []):
            key = (package.get("name"), package.get("version"), package.get("source"))
            if key in self.packages:
                raise ValueError(f"duplicate lock package: {key}")
            self.packages[key] = package
            self.by_name[key[0]].append(key)
            self.by_version[key[:2]].append(key)

    def resolve(self, dependency):
        name, version, source = dependency_identity(dependency)
        if version is None:
            candidates = self.by_name.get(name, [])
        elif source is None:
            candidates = self.by_version.get((name, version), [])
        else:
            key = (name, version, source)
            candidates = [key] if key in self.packages else []
        if len(candidates) != 1:
            reason = "ambiguous" if candidates else "unresolved"
            raise ValueError(f"{reason} lock dependency: {dependency!r}")
        return candidates[0]


def forbidden_core_dependencies(lock):
    """List renderer packages in caelum-core's locked dependency closure."""
    packages = Lockfile(lock)
    core = packages.by_name.get("caelum-core", [])
    if len(core) != 1:
        raise ValueError("Cargo.lock must contain exactly one caelum-core package")
    found = set()
    seen = set()
    pending = deque(core)
    while pending:
        key = pending.popleft()
        if key in seen:
            continue
        seen.add(key)
        if forbidden(key[0]):
            found.add(key[0])
        for dependency in packages.packages[key].get("dependencies", []):
            pending.append(packages.resolve(dependency))
    return sorted(found)


def check_repository(root):
    path = Path(root) / "Cargo.lock"
    try:
        lock = tomllib.loads(path.read_text())
        found = forbidden_core_dependencies(lock)
    except (OSError, ValueError, tomllib.TOMLDecodeError) as error:
        return [f"Cargo.lock: {error}"]
    return [
        f"Cargo.lock: caelum-core dependency closure contains {name}"
        for name in found
    ]


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=".", help="checked-out repository root")
    args = parser.parse_args(argv)
    errors = check_repository(Path(args.root).resolve())
    for error in errors:
        print(f"ERROR {error}")
    print(f"Contracts: {len(errors)} errors")
    return bool(errors)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
