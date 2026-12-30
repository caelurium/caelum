from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from ci_scope import SCENES, SMOKE, scope

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apps/desktop/preview"))
from capture import capture_plan, changed_labels


class ScopeTests(unittest.TestCase):
    def test_only_documentation_skips_compilation(self):
        docs = ["README.md", "docs/linux.md"]
        checks = scope(docs)
        self.assertEqual(checks["docs"], "true")
        self.assertEqual(checks["native_desktop"], "false")
        self.assertEqual(scope(docs + ["crates/caelum-core/src/lib.rs"])["docs"], "false")
        fixture = scope(docs + ["docs/design/workspace.json"])
        self.assertEqual(fixture["native_desktop"], "true")
        self.assertIn("home", fixture["previews"].split())

    def test_only_application_paths_use_one_linux_package(self):
        for path in ("apps/cli/src/main.rs", "apps/desktop/src/main.rs",
                     "crates/caelum-core/src/application/persistence.rs"):
            with self.subTest(path=path):
                checks = scope([path, "README.md"])
                self.assertEqual(checks["macos_package"], "true")
                self.assertEqual(checks["linux_package"], "true")
                self.assertEqual(checks["package_arm64"], "false")

        for path in ("scripts/release/linux_appimage.py", ".github/workflows/ci.yml",
                     "apps/desktop/assets/linux/AppRun", "Cargo.lock", "apps/desktop/build.rs",
                     "crates/caelum-core/Cargo.toml", ".cargo/config.toml", "scripts/dev/ci_scope.py"):
            with self.subTest(path=path):
                checks = scope(["apps/desktop/src/main.rs", path])
                self.assertEqual(checks["package_arm64"], "true")
        self.assertEqual(scope([])["package_arm64"], "true")

    def test_package_changes_always_exercise_release_paths(self):
        jobs = {"native_desktop", "linux_package", "macos_package"}

        def selected(paths):
            checks = scope(paths)
            return {job for job in jobs if checks[job] == "true"}

        self.assertEqual(selected([]), jobs)
        tooling = ["README.md", "Makefile", ".github/workflows/codeql.yml"]
        self.assertEqual(scope(tooling)["docs"], "false")
        self.assertEqual(selected(tooling), set())
        linux = ".github/workflows/linux-desktop.yml"
        mac = "scripts/release/package_macos_assets.sh"
        self.assertEqual(selected(tooling + [linux]), {"linux_package"})
        self.assertEqual(scope(tooling + [linux])["package_arm64"], "true")
        self.assertEqual(selected([mac]), {"macos_package"})
        self.assertEqual(scope([mac])["package_arm64"], "false")
        self.assertEqual(selected([mac, "scripts/release/package_linux_assets.sh"]),
                         {"macos_package", "linux_package"})
        previews = ".github/workflows/previews.yml"
        self.assertEqual(selected([previews, "apps/desktop/preview/capture.py"]), {"native_desktop"})
        self.assertIn("home", scope([previews])["previews"].split())
        for path in ("scripts/release/smoke_update.py", "apps/desktop/Cargo.toml",
                     "Cargo.lock", "apps/desktop/src/lifecycle/linux.rs",
                     "crates/caelum-core/src/updates/installation/restart.rs",
                     ".github/workflows/ci.yml"):
            with self.subTest(path=path):
                self.assertEqual(selected([path]), jobs)
                self.assertEqual(selected([linux, path]), jobs)

    def test_only_desktop_rust_and_docs_can_drop_portable_jobs(self):
        desktop = ["apps/desktop/src/main.rs", "docs/desktop.md"]
        checks = scope(desktop)
        self.assertEqual(checks["desktop_only"], "true")
        self.assertEqual(checks["docs"], "false")
        self.assertEqual(checks["native_desktop"], "true")
        self.assertEqual(checks["macos_package"], "true")
        self.assertEqual(checks["linux_package"], "true")
        self.assertIn("home", checks["previews"].split())
        self.assertEqual(scope([])["desktop_only"], "false")
        for path in ("crates/caelum-core/src/lib.rs", "apps/cli/src/main.rs",
                     "apps/desktop/Cargo.toml", "apps/desktop/src/build.rs", "Cargo.lock",
                     ".github/workflows/ci.yml", "scripts/dev/ci_scope.py", "unknown",
                     "docs/design/workspace.json", "Makefile", "scripts/release/linux_appimage.py"):
            with self.subTest(path=path):
                self.assertEqual(scope(desktop + [path])["desktop_only"], "false")

    def test_sidebar_and_settings_cover_both_areas_without_packaging(self):
        checks = scope(["apps/desktop/src/live/sidebar/row.rs", "apps/desktop/src/settings.rs"])
        self.assertEqual(checks["linux_package"], "false")
        self.assertEqual(checks["macos_package"], "false")
        self.assertEqual(checks["native_desktop"], "true")
        labels = checks["previews"].split()
        self.assertTrue({"home", "sidebar-chats", "providers"}.issubset(labels))
        self.assertNotIn("mermaid", labels)
        self.assertEqual(scope(["crates/caelum-core/src/lib.rs"])["previews"], "")

    def test_selected_scenes_exist_in_catalogue(self):
        labels = set(SMOKE).union(*SCENES.values())
        self.assertEqual(len(capture_plan("desktop", Path("out"), labels)), 4 * len(labels))

    def test_changed_previews_include_both_sides_of_moves_and_untracked_sources(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def git(*args):
                subprocess.run(["git", *args], cwd=root, check=True)

            git("init", "-q")
            src = root / "apps/desktop/src"
            src.mkdir(parents=True)
            initial = src / "settings.rs"
            initial.write_text("fn example() {}\n")
            git("add", ".")
            git("-c", "user.name=Fixture", "-c", "user.email=test@example.org",
                "commit", "--no-gpg-sign", "-qm", "baseline")
            self.assertEqual(set(changed_labels("HEAD", root)), set(SMOKE))
            initial.rename(src / "diagrams.rs")
            git("add", "-A")
            (src / "commands.rs").touch()
            labels = changed_labels("HEAD", root)
            self.assertTrue({"providers", "mermaid", "command-palette", *SMOKE}.issubset(labels))
            self.assertNotIn("terminal", labels)
