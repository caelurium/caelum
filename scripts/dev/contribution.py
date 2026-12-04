#!/usr/bin/env python3
"""Check pull request commits and the base pull request template."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = ".github/PULL_REQUEST_TEMPLATE.md"
COMMIT = re.compile(r"[a-z][a-z0-9-]*(?:\([^()\r\n]+\))?!?: \S[^\r\n]*")
HEADING = re.compile(r"^ {0,3}(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$", re.MULTILINE)
COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
DEPENDABOT = {"dependabot[bot]", "dependabot-preview[bot]"}


def git(repo, *arguments):
    result = subprocess.run(
        ["git", *arguments], cwd=repo, check=True, capture_output=True,
        text=True, encoding="utf-8", errors="replace",
    )
    return result.stdout


def conventional(subject):
    return COMMIT.fullmatch(subject) is not None


def sections(text):
    text = COMMENT.sub("", text)
    headings = list(HEADING.finditer(text))
    result = []
    for index, heading in enumerate(headings):
        level = len(heading.group(1))
        end = next(
            (later.start() for later in headings[index + 1 :] if len(later.group(1)) <= level),
            len(text),
        )
        result.append((level, heading.group(2).strip(), text[heading.end() : end].strip()))
    return result


def template_errors(template, body):
    required = sections(template)
    if not required:
        return [f"base {TEMPLATE} has no sections"]
    actual = sections(body)
    errors = []
    position = 0
    for level, title, _ in required:
        while position < len(actual) and actual[position][:2] != (level, title):
            position += 1
        if position == len(actual):
            errors.append(f"missing or out-of-order section {'#' * level} {title}")
            continue
        if not actual[position][2]:
            errors.append(f"empty section {'#' * level} {title}")
        position += 1
    return errors


def check(repo, base, head, body, author):
    errors = [
        f"commit subject is not conventional: {subject!r}"
        for subject in git(repo, "log", "--no-merges", "--format=%s", f"{base}..{head}").splitlines()
        if not conventional(subject)
    ]
    if author.casefold() not in DEPENDABOT:
        template = git(repo, "show", f"{base}:{TEMPLATE}")
        errors.extend(template_errors(template, body))
    return errors


def main():
    try:
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
        pull = event["pull_request"]
        base, head = pull["base"]["sha"], pull["head"]["sha"]
        body = pull.get("body") or ""
        author = (pull.get("user") or {}).get("login") or ""
        errors = check(ROOT, base, head, body, author)
    except (KeyError, OSError, TypeError, ValueError, subprocess.CalledProcessError) as error:
        print(f"contribution: cannot check pull request: {error}", file=sys.stderr)
        return 1
    if errors:
        print("contribution: check failed", file=sys.stderr)
        for error in errors:
            print(f"  {error}", file=sys.stderr)
        return 1
    print("contribution: check passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
