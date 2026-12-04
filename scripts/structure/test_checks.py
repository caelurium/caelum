import tempfile
import unittest
from pathlib import Path

import checks


ROOT = Path(__file__).resolve().parents[2]
REGISTRY = "registry+https://example.invalid/index"
GIT = "git+https://example.invalid/rune#0123456789abcdef"


def package(name, version, *dependencies, source=None):
    entry = {"name": name, "version": version, "dependencies": list(dependencies)}
    if source is not None:
        entry["source"] = source
    return entry


class DependencyTests(unittest.TestCase):
    def test_rejects_direct_renderer_dependency(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", f"rune 0.13.0 ({REGISTRY})"),
                package("rune", "0.13.0", source=REGISTRY),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), ["rune"])

    def test_rejects_transitive_renderer_dependency(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "bridge 1.0.0"),
                package("bridge", "1.0.0", "rune-kit 0.1.0"),
                package("rune-kit", "0.1.0"),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), ["rune-kit"])

    def test_terminates_on_dependency_cycles(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "a 1.0.0"),
                package("a", "1.0.0", "b 1.0.0"),
                package("b", "1.0.0", "a 1.0.0"),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), [])

    def test_allows_platform_and_protocol_dependencies(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "caelum-protocol 0.1.0", "serde 1.0.0"),
                package("caelum-protocol", "0.1.0", "serde 1.0.0"),
                package("serde", "1.0.0"),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), [])

    def test_ignores_unrelated_version_of_shared_package(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "bridge 1.0.0"),
                package("bridge", "1.0.0"),
                package("bridge", "2.0.0", "rune 0.13.0"),
                package("rune", "0.13.0"),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), [])

    def test_follows_qualified_version_edge(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "bridge 2.0.0"),
                package("bridge", "1.0.0"),
                package("bridge", "2.0.0", "rune 0.13.0"),
                package("rune", "0.13.0"),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), ["rune"])

    def test_disambiguates_source_qualifiers(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", f"bridge 1.0.0 ({REGISTRY})"),
                package("bridge", "1.0.0", "rune 0.13.0", source=REGISTRY),
                package("bridge", "1.0.0", source=GIT),
                package("rune", "0.13.0", source=REGISTRY),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), ["rune"])

    def test_source_qualifier_can_select_safe_duplicate(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", f"bridge 1.0.0 ({GIT})"),
                package("bridge", "1.0.0", "rune 0.13.0", source=REGISTRY),
                package("bridge", "1.0.0", source=GIT),
                package("rune", "0.13.0", source=REGISTRY),
            ]
        }
        self.assertEqual(checks.forbidden_core_dependencies(lock), [])

    def test_rejects_ambiguous_unqualified_dependency(self):
        lock = {
            "package": [
                package("caelum-core", "0.1.0", "bridge"),
                package("bridge", "1.0.0"),
                package("bridge", "2.0.0"),
            ]
        }
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            checks.forbidden_core_dependencies(lock)

    def test_rejects_unresolved_dependency(self):
        lock = {"package": [package("caelum-core", "0.1.0", "missing 1.0.0")]}
        with self.assertRaisesRegex(ValueError, "unresolved"):
            checks.forbidden_core_dependencies(lock)

    def test_requires_single_core_package(self):
        with self.assertRaisesRegex(ValueError, "caelum-core"):
            checks.forbidden_core_dependencies(
                {"package": [package("caelum-protocol", "0.1.0")]}
            )


class RepositoryTests(unittest.TestCase):
    def test_contracts_pass_on_repository(self):
        self.assertEqual(checks.check_repository(ROOT), [])

    def test_missing_lockfile_is_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            errors = checks.check_repository(Path(directory))
        self.assertEqual(len(errors), 1)
        self.assertIn("Cargo.lock", errors[0])


if __name__ == "__main__":
    unittest.main()
