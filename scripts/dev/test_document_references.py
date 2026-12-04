"""Local artifacts in Markdown inline links must ship in the checkout."""

import posixpath
import re
import subprocess
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[2]
LINK = re.compile(r"""\]\((?:<([^>]+)>|([^\s()]+))(?:\s+"[^"]*")?\)""")


def missing_targets(document, text, tracked):
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        marker = re.match(r"^ {0,3}(`{3,}|~{3,})(.*)$", line)
        if fence:
            if marker and marker[1].startswith(fence) and not marker[2].strip():
                fence = None
            continue
        if marker:
            fence = marker[1]
            continue
        for match in LINK.finditer(re.sub(r"(`+).*?\1", "", line)):
            destination = match[1] or match[2]
            url = urlsplit(destination)
            if url.scheme or url.netloc or not url.path:
                continue
            path = unquote(url.path)
            target = posixpath.normpath(posixpath.join(posixpath.dirname(document), path))
            if target not in tracked:
                yield f"{document}:{number}: untracked target {destination}"


class DocumentReferences(unittest.TestCase):
    def test_tracked_documents(self):
        paths = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
        tracked = set(paths)
        for path in paths:
            tracked.update(str(parent) for parent in Path(path).parents)
        errors = [
            error
            for path in paths if path.lower().endswith(".md")
            for error in missing_targets(path, (ROOT / path).read_text(), tracked)
        ]
        self.assertEqual(errors, [])

    def test_only_local_inline_destinations(self):
        text = """![ok](../a%20b.png#image) [missing](asset.png) [local](#anchor)
`[sample](missing)` [external](https://example.org) [directory](sub/)
````markdown
```
[sample](missing)
````
![missing](<bad image.png>)
"""
        self.assertEqual(list(missing_targets("docs/spec.md", text, {"a b.png", "docs/sub"})), [
            "docs/spec.md:1: untracked target asset.png",
            "docs/spec.md:7: untracked target bad image.png",
        ])
