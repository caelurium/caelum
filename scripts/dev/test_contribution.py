from pathlib import Path
import subprocess
import tempfile
import unittest

from contribution import check, conventional, sections, template_errors

TEMPLATE = """## Description

<!-- Describe the changes in this pull request -->

## Changes in this pull request

<!-- Bullet point list of the changes in this pull request -->
"""

BODY = """## Description

Adds contribution checks.

## Changes in this pull request

- Checks commit subjects.
- Checks the template sections.
"""


def git(repo, *arguments):
    return subprocess.run(
        ["git", *arguments],
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()


class ConventionalCommitTests(unittest.TestCase):
    def test_accepts_conventional_subjects(self):
        for subject in [
            "feat: add contribution checks",
            "fix(core): keep the previous result",
            "chore(deps)!: drop an old dependency",
            "revert: restore the previous behavior",
        ]:
            with self.subTest(subject=subject):
                self.assertTrue(conventional(subject))

    def test_rejects_other_subjects(self):
        for subject in [
            "Update contribution checks",
            "feat add contribution checks",
            "feat:",
            "Feat: add contribution checks",
            "Merge pull request #1 from example/branch",
        ]:
            with self.subTest(subject=subject):
                self.assertFalse(conventional(subject))


class TemplateTests(unittest.TestCase):
    def test_sections_must_be_ordered_and_nonempty(self):
        self.assertEqual(template_errors(TEMPLATE, BODY), [])
        self.assertEqual(
            template_errors(TEMPLATE, "## Description\n\n<!-- only a comment -->\n\n## Changes in this pull request\n\nText\n"),
            ["empty section ## Description"],
        )
        self.assertEqual(
            template_errors(TEMPLATE, "## Changes in this pull request\n\nText\n\n## Description\n\nText\n"),
            ["missing or out-of-order section ## Changes in this pull request"],
        )

    def test_comments_do_not_create_sections(self):
        self.assertEqual(
            sections("<!-- ## Hidden -->\n## Description\n\nText\n"),
            [(2, "Description", "Text")],
        )


class RepositoryTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.repo = Path(temporary.name)
        git(self.repo, "init", "-q", "-b", "main")
        git(self.repo, "config", "user.name", "Contribution Test")
        git(self.repo, "config", "user.email", "contribution@example.com")
        git(self.repo, "config", "commit.gpgsign", "false")

    def write(self, path, text):
        target = self.repo / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)

    def commit(self, message, path=None, text=None):
        if path is not None:
            self.write(path, text or "")
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", message)
        return git(self.repo, "rev-parse", "HEAD")

    def template_commit(self):
        return self.commit("chore: add the pull request template", ".github/PULL_REQUEST_TEMPLATE.md", TEMPLATE)

    def test_range_skips_merge_commits(self):
        base = self.template_commit()
        git(self.repo, "checkout", "-q", "-b", "side")
        self.commit("fix: change the side", "side.txt", "side\n")
        git(self.repo, "checkout", "-q", "main")
        self.commit("feat: change main", "main.txt", "main\n")
        git(self.repo, "merge", "-q", "--no-ff", "side", "-m", "Merge pull request #12 from example/side")

        head = git(self.repo, "rev-parse", "HEAD")
        self.assertEqual(check(self.repo, base, head, BODY, "contributor"), [])

    def test_base_template_is_used(self):
        base = self.template_commit()
        head = self.commit(
            "docs: replace the template headings",
            ".github/PULL_REQUEST_TEMPLATE.md",
            "## Introduction\n",
        )

        self.assertEqual(check(self.repo, base, head, BODY, "contributor"), [])
        errors = check(self.repo, base, head, "## Introduction\n\nText\n", "contributor")
        self.assertEqual(len(errors), 2)
        self.assertTrue(all("missing or out-of-order" in error for error in errors))

    def test_dependabot_does_not_need_the_template(self):
        base = self.template_commit()
        head = self.commit("chore(deps): bump an example dependency", "Cargo.toml", "[workspace]\n")

        self.assertEqual(check(self.repo, base, head, "", "dependabot[bot]"), [])
        self.assertEqual(len(check(self.repo, base, head, "", "contributor")), 2)

    def test_reports_nonconventional_commits(self):
        base = self.template_commit()
        head = self.commit("Update the example", "example.txt", "example\n")

        errors = check(self.repo, base, head, BODY, "contributor")
        self.assertEqual(errors, ["commit subject is not conventional: 'Update the example'"])


if __name__ == "__main__":
    unittest.main()
