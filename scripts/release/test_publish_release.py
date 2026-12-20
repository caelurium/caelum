import hashlib
import json
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

from publish_release import (
    asset_names, installation_notes, main, parse_checksums, prepare_assets, prepare_handoff,
    release_for_tag, release_has_intel, release_has_linux, verify_remote_assets,
)


class GitHubFixture:
    def __init__(self, tag):
        self.tag = tag
        self.release = None
        self.files = {}
        self.calls = []

    def snapshot(self, *_):
        if self.release is None:
            return None
        return {
            **self.release,
            "assets": [
                {"name": name, "size": len(data), "state": "uploaded",
                 "digest": f"sha256:{hashlib.sha256(data).hexdigest()}"}
                for name, data in self.files.items()
            ],
        }

    def gh(self, *args):
        self.calls.append(args)
        if args[:2] == ("release", "download"):
            name = args[args.index("--pattern") + 1]
            (Path(args[args.index("--dir") + 1]) / name).write_bytes(self.files[name])
        else:
            raise AssertionError(f"Unexpected GitHub command: {args}")
        return ""


class PublishingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.tag = "v0.1.6"
        for name in asset_names(self.tag):
            (self.directory / name).write_bytes(name.encode())
        self.github = GitHubFixture(self.tag)
        for name, replacement in [("gh", self.github.gh), ("release_for_tag", self.github.snapshot)]:
            mock = patch(f"publish_release.{name}", replacement)
            mock.start()
            self.addCleanup(mock.stop)

    def handoff(self, linux=True):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        output = Path(temp.name)
        prepare_handoff("caelurium/caelum", self.tag, self.directory, output, linux=linux, intel=False)
        config = tomllib.loads((output / "release.toml").read_text())
        names = {name.replace("{version}", self.tag[1:]) for name in config["artifacts"]["files"].values()}
        self.assertEqual(names, asset_names(self.tag, linux))
        notes = (output / "installation.md").read_text()
        self.assertTrue(all(name in notes for name in names))
        self.assertEqual(self.github.calls, [])

    def seed(self, linux=True):
        self.github.release = {"id": 17, "draft": False}
        prepare_assets(self.directory, self.tag, linux)
        self.github.files = {p.name: p.read_bytes() for p in self.directory.iterdir()}

    def verify(self, **layout):
        verify_remote_assets("example/caelum", self.tag, self.github.snapshot(), **layout)

    def test_handoff_is_local_and_includes_installation_notes(self):
        self.handoff()
        self.assertIsNone(self.github.release)

    def test_corrupt_published_assets_are_rejected(self):
        self.seed()
        self.github.files[f"Caelum-{self.tag}-aarch64.dmg"] = b"changed"
        with self.assertRaisesRegex(SystemExit, "mismatch"):
            self.verify()

    def test_wrong_or_missing_architecture_assets_do_not_create_a_release(self):
        (self.directory / f"Caelum-{self.tag}-aarch64.dmg").unlink()
        with self.assertRaisesRegex(SystemExit, "complete release asset set"):
            self.handoff()
        self.assertIsNone(self.github.release)

    def test_legacy_assets_without_github_digests_are_downloaded_and_hashed(self):
        self.seed()
        snapshot = self.github.snapshot()
        for asset in snapshot["assets"]:
            asset.pop("digest")
        self.github.calls.clear()
        verify_remote_assets("example/caelum", self.tag, snapshot)
        self.assertEqual(len(self.github.calls), len(asset_names(self.tag)) + 1)

    def test_missing_linux_architecture_blocks_publication(self):
        (self.directory / f"Caelum-{self.tag}-aarch64.AppImage").unlink()
        with self.assertRaisesRegex(SystemExit, "complete release asset set"):
            self.handoff()
        self.assertIsNone(self.github.release)

    def test_apple_silicon_macos_only_releases_recover_without_adding_assets(self):
        for path in self.directory.glob("*.AppImage"):
            path.unlink()
        self.handoff(linux=False)
        self.seed(linux=False)
        self.verify(linux=False)
        with self.assertRaisesRegex(SystemExit, "missing"):
            self.verify()

    def test_published_intel_releases_keep_their_original_assets_and_checksums(self):
        self.github.release = {"id": 17, "draft": False}
        self.github.files = {name: name.encode() for name in asset_names(self.tag, linux=False, intel=True)}
        self.github.files["SHA256SUMS"] = "".join(
            f"{hashlib.sha256(data).hexdigest()}  {name}\n"
            for name, data in sorted(self.github.files.items())
        ).encode()
        original = dict(self.github.files)
        self.verify(linux=False, intel=True)
        self.assertEqual(self.github.files, original)
        self.assertTrue(all(call[:2] == ("release", "download") for call in self.github.calls))
        del self.github.files[f"Caelum-{self.tag}-x86_64.dmg"]
        with self.assertRaisesRegex(SystemExit, "missing"):
            self.verify(linux=False, intel=True)

    def test_retired_unpublished_tags_stop_before_building_or_publishing(self):
        with self.assertRaisesRegex(SystemExit, "Intel macOS releases are retired"):
            prepare_handoff("example/caelum", self.tag, self.directory, self.directory, linux=False, intel=True)
        with patch("publish_release.release_has_intel", return_value=True), \
                patch("publish_release.release_has_linux", return_value=False), \
                patch("sys.argv", ["publish_release.py", "--check"]), \
                patch.dict("os.environ", {"RELEASE_TAG": self.tag, "GITHUB_REPOSITORY": "example/caelum"}):
            with self.assertRaisesRegex(SystemExit, "Intel macOS releases are retired"):
                main()
        self.assertIsNone(self.github.release)
        self.assertEqual(self.github.calls, [])

    def test_new_releases_reject_unexpected_intel_assets(self):
        (self.directory / f"Caelum-{self.tag}-x86_64.dmg").write_text("retired architecture")
        with self.assertRaisesRegex(SystemExit, "complete release asset set"):
            self.handoff()
        self.assertIsNone(self.github.release)


class AssetTests(unittest.TestCase):
    def test_macos_architectures_come_from_the_tag_not_the_current_checkout(self):
        with patch("publish_release.subprocess.check_output", return_value=""):
            self.assertTrue(release_has_intel("v0.1.84"))
        with patch("publish_release.subprocess.check_output", side_effect=[
            "scripts/release/macos-architectures.json\n", '["aarch64"]',
        ]) as git:
            self.assertFalse(release_has_intel("v1.2.3"))
            self.assertIn("v1.2.3:scripts/release/macos-architectures.json", git.call_args.args[0])
        with patch("publish_release.subprocess.check_output", side_effect=subprocess.CalledProcessError(1, ["git"])):
            with self.assertRaises(subprocess.CalledProcessError):
                release_has_intel("v9.9.9")
        with patch("publish_release.subprocess.check_output", side_effect=["manifest", '["unexpected"]']):
            with self.assertRaisesRegex(SystemExit, "Unknown macOS release architectures"):
                release_has_intel("v1.2.3")

    def test_release_layout_comes_from_the_tag_not_the_current_checkout(self):
        with patch("publish_release.subprocess.check_output", return_value=""):
            self.assertFalse(release_has_linux("v0.1.84"))
        with patch("publish_release.subprocess.check_output", side_effect=[
            "scripts/release/asset-layout.json\n", '{"version": 1, "linux_desktop": true}',
        ]) as git:
            self.assertTrue(release_has_linux("v1.2.3"))
            self.assertIn("v1.2.3:scripts/release/asset-layout.json", git.call_args.args[0])
        with patch("publish_release.subprocess.check_output", side_effect=subprocess.CalledProcessError(1, ["git"])):
            with self.assertRaises(subprocess.CalledProcessError):
                release_has_linux("v9.9.9")
        with patch("publish_release.subprocess.check_output", side_effect=["manifest", '{"version": 2}']):
            with self.assertRaisesRegex(SystemExit, "Unknown release asset layout"):
                release_has_linux("v1.2.3")

    def test_checksums_are_repeatable_and_do_not_include_the_manifest_itself(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for name in asset_names("v1.2.3"):
                (directory / name).write_text(name)
            expected = prepare_assets(directory, "v1.2.3")
            self.assertEqual(prepare_assets(directory, "v1.2.3"), expected)
            text = (directory / "SHA256SUMS").read_text()
            self.assertEqual(parse_checksums(text, "v1.2.3"), expected)
            with self.assertRaises(SystemExit):
                parse_checksums(text + text.splitlines()[0], "v1.2.3")
            with self.assertRaises(SystemExit):
                parse_checksums(text.replace("Caelum-", "../Caelum-"), "v1.2.3")

    def test_tag_lookup_finds_drafts_by_release_id(self):
        draft = {"id": 17, "draft": True, "assets": []}
        with patch("publish_release.gh", side_effect=[
            json.dumps({"data": {"repository": {"release": {"databaseId": 17}}}}),
            json.dumps(draft),
        ]) as command:
            self.assertEqual(release_for_tag("example/caelum", "v1.2.3"), draft)
            command.assert_called_with("api", "repos/example/caelum/releases/17")

    def test_missing_release_is_a_successful_null_lookup(self):
        with patch("publish_release.gh", return_value=json.dumps({
            "data": {"repository": {"release": None}},
        })):
            self.assertIsNone(release_for_tag("example/caelum", "v1.2.3"))

    def test_api_errors_are_not_mistaken_for_a_missing_release(self):
        with patch("publish_release.gh", side_effect=subprocess.CalledProcessError(1, ["gh", "api"])):
            with self.assertRaises(subprocess.CalledProcessError):
                release_for_tag("example/caelum", "v1.2.3")

    def test_installation_notes_identify_architectures_and_the_no_apple_account_setup(self):
        notes = installation_notes("example/caelum", "v1.2.3")
        for name in asset_names("v1.2.3"):
            self.assertIn(name, notes)
        self.assertIn("ad-hoc signed and not notarized", notes)
        self.assertIn("Open Anyway", notes)
        self.assertIn("SHA256SUMS", notes)
        self.assertIn("--install", notes)
        self.assertIn("glibc 2.35", notes)
        self.assertNotIn("AppImage", installation_notes("example/caelum", "v0.1.84", linux=False))
        self.assertNotIn("x86_64.dmg", notes)
        self.assertNotIn("x86_64-apple-darwin", notes)


if __name__ == "__main__":
    unittest.main()
