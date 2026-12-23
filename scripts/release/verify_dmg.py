"""Verify the finished image, allowing a short window for file locks to clear."""

import os
import subprocess
import sys
import time


def report_holders(image: str) -> None:
    try:
        result = subprocess.run(
            ["lsof", "-nP", image], stdout=sys.stderr, timeout=3,
        )
        if result.returncode:
            print(f"lsof found no visible holder for {image} (exit {result.returncode})", file=sys.stderr)
    except (OSError, subprocess.TimeoutExpired) as error:
        print(f"Could not inspect DMG holders: {error}", file=sys.stderr)


def verify_dmg(image: str) -> None:
    delays = (1, 2, 4, 8, 16)
    for attempt in range(len(delays) + 1):
        result = subprocess.run(
            ["hdiutil", "verify", "-nocache", image],
            env={**os.environ, "LC_ALL": "C"}, stderr=subprocess.PIPE, text=True,
        )
        sys.stderr.write(result.stderr)
        if result.returncode == 0:
            return
        if "verify failed - Resource temporarily unavailable" not in result.stderr:
            raise SystemExit(result.returncode)
        if attempt in (0, len(delays)):
            report_holders(image)
        if attempt == len(delays):
            raise SystemExit(f"DMG still busy after {attempt + 1} attempts: {image}")
        delay = delays[attempt]
        print(f"DMG busy on attempt {attempt + 1}; retrying {image} in {delay}s", file=sys.stderr)
        time.sleep(delay)


if __name__ == "__main__":
    verify_dmg(sys.argv[1])
