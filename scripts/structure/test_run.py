import hashlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import run


class Response:
    def __init__(self, content):
        self.content = content

    def __enter__(self):
        return self

    def __exit__(self, *args):
        pass

    def read(self):
        return self.content


def digests(contents):
    return {name: hashlib.sha256(content).hexdigest() for name, content in contents.items()}


class RunnerTests(unittest.TestCase):
    def test_cached_checker_runs_with_forwarded_arguments(self):
        contents = {"check.py": b"checker", "rust.py": b"helper"}
        with tempfile.TemporaryDirectory() as directory, \
                mock.patch.object(run, "FILES", digests(contents)), \
                mock.patch.object(run, "cache_directory", return_value=Path(directory)), \
                mock.patch.object(run.urllib.request, "urlopen") as urlopen, \
                mock.patch.object(run.subprocess, "run", return_value=subprocess.CompletedProcess([], 7)) as execute:
            scripts = Path(directory)
            for name, content in contents.items():
                (scripts / name).write_bytes(content)
            self.assertEqual(run.main(["--base", "HEAD"]), 7)
        urlopen.assert_not_called()
        execute.assert_called_once_with([sys.executable, str(scripts / "check.py"), "--base", "HEAD"])

    def test_missing_checker_is_downloaded_and_run(self):
        contents = {"check.py": b"checker", "rust.py": b"helper"}
        requested = []

        def urlopen(url, timeout):
            requested.append(url)
            return Response(contents[url.rsplit("/", 1)[1]])

        with tempfile.TemporaryDirectory() as directory, \
                mock.patch.object(run, "FILES", digests(contents)), \
                mock.patch.object(run, "cache_directory", return_value=Path(directory)), \
                mock.patch.object(run.urllib.request, "urlopen", side_effect=urlopen), \
                mock.patch.object(run.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as execute, \
                mock.patch("sys.stderr", new_callable=io.StringIO) as stderr:
            self.assertEqual(run.main(["--update-exceptions"]), 0)
            scripts = Path(directory)
            self.assertEqual((scripts / "check.py").read_bytes(), contents["check.py"])
            self.assertEqual((scripts / "rust.py").read_bytes(), contents["rust.py"])
        self.assertEqual(requested, [f"{run.SOURCE}/check.py", f"{run.SOURCE}/rust.py"])
        self.assertIn("Fetching rust-structure", stderr.getvalue())
        execute.assert_called_once_with([sys.executable, str(scripts / "check.py"), "--update-exceptions"])

    def test_checksum_mismatch_fails_before_running(self):
        contents = {"check.py": b"checker", "rust.py": b"helper"}
        with tempfile.TemporaryDirectory() as directory, \
                mock.patch.object(run, "FILES", digests(contents)), \
                mock.patch.object(run, "cache_directory", return_value=Path(directory)), \
                mock.patch.object(run.urllib.request, "urlopen", return_value=Response(b"tampered")), \
                mock.patch.object(run.subprocess, "run") as execute, \
                mock.patch("sys.stderr", new_callable=io.StringIO) as stderr:
            self.assertEqual(run.main([]), 1)
        execute.assert_not_called()
        self.assertIn("checksum mismatch", stderr.getvalue())

    def test_cache_directory_uses_xdg_cache_home(self):
        with tempfile.TemporaryDirectory() as directory, \
                mock.patch.dict(run.os.environ, {"XDG_CACHE_HOME": directory}):
            self.assertEqual(
                run.cache_directory(),
                Path(directory) / "caelum" / "rust-structure" / run.REVISION,
            )


if __name__ == "__main__":
    unittest.main()
