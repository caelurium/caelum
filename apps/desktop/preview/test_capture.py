import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

from capture import EXPECTATIONS, READINESS_AT, Expect, NotReady, capture_all, capture_plan, check_expectations, check_window_chrome

MERMAID = (("figure", "Mermaid"), ("img", "Mermaid diagram"))
FALLBACK_SOURCE = "flowchart LR\n  A -->"


def fixture_plan(output, scene="mermaid"):
    return [(scene, [
        "fixture", "--scene", scene, "--at", READINESS_AT[0],
        "--snap", str(output / f"{scene}.png"),
        "--tree", str(output / f"{scene}.json"),
    ], None, EXPECTATIONS[scene])]


class CaptureTests(unittest.TestCase):
    def test_shards_cover_an_uneven_catalogue_and_reject_incomplete_results(self):
        from capture import shard_plan
        from collect import collect

        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            plan = capture_plan(Path("caelum-desktop"), output)[:11]
            for index in range(1, 5):
                captures = []
                for name, *_ in shard_plan(plan, index, 4):
                    captures.append(dict(name=name, error=None, attempts=1))
                    for suffix in (".png", ".json"):
                        (output / f"{name}{suffix}").touch()
                part = output / f"manifest-{index}.json"
                part.write_text(json.dumps(dict(captures=captures, workers=3, retries=0, elapsed_seconds=1)))
            with patch("collect.capture_plan", return_value=plan):
                last_shard = part.read_text()
                part.unlink()
                with self.assertRaisesRegex(ValueError, "missing"):
                    collect(output, 42)
                part.write_text(last_shard)
                collect(output, 42)
                manifest = json.loads((output / "manifest.json").read_text())
                self.assertEqual([c["name"] for c in manifest["captures"]], [item[0] for item in plan])
                self.assertEqual(manifest["completed"], len(plan))
                self.assertEqual(manifest["build_seconds"], 42)
                self.assertFalse(list(output.glob("manifest-*.json")))
            for shard in ((0, 4), (5, 4), (1, 12)):
                with self.assertRaises(ValueError):
                    shard_plan(plan, *shard)

    def test_parallel_work_is_bounded_and_manifest_keeps_plan_order(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            active = peak = 0
            lock = threading.Lock()
            barrier = threading.Barrier(2)

            def child(command, **kwargs):
                nonlocal active, peak
                name = command[0]
                with lock:
                    active += 1
                    peak = max(peak, active)
                barrier.wait(timeout=5)
                (output / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\nfixture")
                (output / f"{name}.json").write_text('{"fixture": true}')
                with lock:
                    active -= 1
                return subprocess.CompletedProcess(command, 0, name, "")

            plan = [(f"capture-{index}", [f"capture-{index}"], None, None) for index in range(8)]
            with patch("capture.subprocess.run", side_effect=child):
                capture_all(plan, output, workers=2)
            manifest = json.loads((output / "manifest.json").read_text())
            self.assertEqual(peak, 2)
            self.assertEqual(manifest["completed"], 8)
            self.assertEqual([item["name"] for item in manifest["captures"]], [item[0] for item in plan])
            self.assertTrue(all((output / f"{item[0]}.log").read_text() == item[0] for item in plan))

    def test_failures_timeouts_and_missing_outputs_cannot_reuse_stale_success(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            plan = [
                ("failed", [sys.executable, "-c", "print('child failure'); raise SystemExit(3)"], None, None),
                ("timeout", [sys.executable, "-c", "import time; print('waiting', flush=True); time.sleep(30)"], None, None),
                ("missing", [sys.executable, "-c", "pass"], None, None),
            ]
            for name, *_ in plan:
                (output / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\nold")
                (output / f"{name}.json").write_text('{}')
            with self.assertRaisesRegex(RuntimeError, "3 captures failed"):
                capture_all(plan, output, workers=2, timeout=0.5)
            manifest = json.loads((output / "manifest.json").read_text())
            self.assertEqual(manifest["completed"], 0)
            self.assertEqual(len(manifest["captures"]), 3)
            self.assertIn("child failure", (output / "failed.log").read_text())
            self.assertIn("exceeded", (output / "timeout.log").read_text())
            self.assertFalse(list(output.glob("*.png")))

    def test_plan_covers_both_themes_sizes_and_interaction_inputs(self):
        output = Path("preview-results")
        plan = capture_plan(Path("caelum-desktop"), output)
        names = [item[0] for item in plan]
        self.assertEqual(len(names), len(set(names)))
        for theme in ("dark", "light"):
            for suffix in ("", "-small"):
                name = f"rune-{theme}-patch-expanded{suffix}"
                _, command, events, _ = next(item for item in plan if item[0] == name)
                self.assertEqual(command[command.index("--at") + 1], "1.8")
                self.assertEqual(command[command.index("--script") + 1], str(output / f"{name}-input.json"))
                self.assertTrue(events)
        _, command, _, _ = next(item for item in plan if item[0] == "rune-dark-files")
        self.assertEqual(command[command.index("--at") + 1], "1")
        self.assertNotIn("--realtime", command)
        for label, expect in (
            (
                "approval-floating",
                Expect(
                    (
                        ("alertdialog", "Approval needed"),
                        ("button", "Allow once"),
                        ("button", "Deny"),
                    )
                ),
            ),
            ("mermaid", Expect(MERMAID)),
            ("mermaid-architecture", Expect(MERMAID)),
            ("mermaid-sequence", Expect(MERMAID)),
            ("markdown-preview", Expect(MERMAID)),
            ("mermaid-fallback", Expect(source=FALLBACK_SOURCE)),
        ):
            for theme in ("dark", "light"):
                for suffix in ("", "-small"):
                    name = f"rune-{theme}-{label}{suffix}"
                    _, command, _, actual = next(item for item in plan if item[0] == name)
                    self.assertEqual(actual, expect)
                    self.assertNotIn("--realtime", command)
                    self.assertIn("--settle", command)
                    self.assertEqual(command[command.index("--at") + 1], "1.6")

    def test_floating_approval_queue_runs_in_both_themes_and_sizes(self):
        output = Path("preview-results")
        plan = capture_plan(
            Path("caelum-desktop"),
            output,
            only=("approval-floating-approve", "approval-floating-decided"),
        )
        self.assertEqual(len(plan), 8)
        for label, expected in (
            (
                "approval-floating-approve",
                ("cargo clippy -p rune --lib -- -D warnings",),
            ),
            (
                "approval-floating-decided",
                (
                    "cargo test -p rune --lib keyboard_focus -- --nocapture",
                    "Waiting for the current decision.",
                    "No open pull requests",
                ),
            ),
        ):
            items = [
                item
                for item in plan
                if item[0].startswith("rune-") and f"-{label}" in item[0]
            ]
            self.assertEqual(len(items), 4)
            for _, command, events, expect in items:
                self.assertTrue(events)
                self.assertEqual(expect.texts, expected)
                self.assertIn("--scene", command)
                self.assertEqual(command[command.index("--scene") + 1], "approval-floating")
                self.assertIn(
                    command[command.index("--size") + 1],
                    ("1280x1000", "800x620"),
                )

    def test_only_captures_named_labels_or_rejects_unknown_ones(self):
        output = Path("preview-results")
        plan = capture_plan(Path("caelum-desktop"), output, only=("mermaid", "markdown-preview"))
        self.assertEqual(len(plan), 8)
        self.assertTrue(all("-mermaid" in item[0] or "-markdown-preview" in item[0] for item in plan))
        with self.assertRaisesRegex(ValueError, "Unknown preview labels: missing"):
            capture_plan(Path("caelum-desktop"), output, only=("missing",))

    def test_window_chrome_includes_native_controls_and_checks_navigation(self):
        plan = capture_plan(Path("caelum-desktop"), Path("previews"),
                            only=("window-chrome", "window-chrome-collapsed"))
        self.assertEqual(len(plan), 8)
        self.assertTrue(all("--chrome" in command for _, command, _, _ in plan))
        titlebar = {"key": "workspace-titlebar", "rect": [0, 0, 1280, 44]}
        toggle = {"key": "sidebar-toggle", "rect": [90, 4, 28, 32], "expanded": True}
        nav = {"key": "sidebar-navigation", "rect": [12, 44, 248, 100]}
        home = {"role": "button", "label": "Home", "rect": [6, 50, 30, 30]}
        prs = {"role": "button", "label": "Pull requests", "rect": [6, 86, 30, 30]}
        tree = {"elements": [titlebar, toggle, nav, home, prs], "viewport": [1280, 1000]}
        diagnostic = "rune: chrome: traffic lights at [16.0, 17.0, 14.0, 14.0], 0 overlapping elements"
        check_window_chrome(tree, False, diagnostic)
        with self.assertRaisesRegex(ValueError, "single Home destination"):
            check_window_chrome({**tree, "elements": [*tree["elements"], home]}, False, diagnostic)
        nav["rect"][1] = 0
        with self.assertRaisesRegex(ValueError, "navigation crosses the titlebar"):
            check_window_chrome(tree, False, diagnostic)

    def test_mermaid_expectations_need_a_visible_image(self):
        elements = [
            {"role": "figure", "label": "Mermaid", "rect": [0, 0, 100, 100]},
            {"role": "img", "label": "Mermaid diagram", "rect": [0, 0, 0, 100]},
        ]
        with self.assertRaisesRegex(ValueError, "no visible img 'Mermaid diagram'"):
            check_expectations({"elements": elements}, Expect(MERMAID))
        elements[1]["rect"] = [0, 0, 100, 100]
        check_expectations({"elements": elements}, Expect(MERMAID))

    def test_malformed_fallback_needs_the_raw_source_block(self):
        expect = Expect(source=FALLBACK_SOURCE)
        elements = [{"role": "code", "rect": [0, 0, 100, 10]}]
        with self.assertRaisesRegex(NotReady, "raw source block is missing"):
            check_expectations({"elements": elements}, expect)
        source = {"role": "text", "text": FALLBACK_SOURCE, "rect": [0, 0, 100, 10], "opacity": 0}
        elements.append(source)
        with self.assertRaisesRegex(NotReady, "raw source block is missing"):
            check_expectations({"elements": elements}, expect)
        source["opacity"] = 1
        check_expectations({"elements": elements}, expect)

    def test_readiness_retries_until_the_visible_figure_mounts_and_keeps_logs(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            calls = []

            def child(command, **kwargs):
                calls.append(list(command))
                name = Path(command[command.index("--snap") + 1]).stem
                ready = len(calls) == 2
                elements = [
                    {"role": "figure", "label": "Mermaid", "rect": [0, 0, 100, 100]},
                    {"role": "img", "label": "Mermaid diagram", "rect": [0, 0, 100, 100]},
                ] if ready else []
                (output / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\nfixture")
                (output / f"{name}.json").write_text(json.dumps({"elements": elements}))
                return subprocess.CompletedProcess(command, 0, f"capture {len(calls)}", "")

            with patch("capture.subprocess.run", side_effect=child):
                capture_all(fixture_plan(output), output, workers=1)
            manifest = json.loads((output / "manifest.json").read_text())
            self.assertEqual(manifest["completed"], 1)
            self.assertEqual(len(calls), 2)
            self.assertNotIn("--realtime", calls[0])
            self.assertIn("--realtime", calls[1])
            self.assertEqual(manifest["retries"], 1)
            self.assertEqual(
                [call[call.index("--at") + 1] for call in calls],
                list(READINESS_AT[:2]),
            )
            log = (output / "mermaid.log").read_text()
            self.assertIn("attempt 1/3 at 1.6s", log)
            self.assertIn("attempt 2/3 at 3.2s", log)
            self.assertIn("capture 1", log)
            self.assertIn("capture 2", log)
            self.assertIn("no visible figure 'Mermaid'", log)

    def test_failed_readiness_is_bounded_and_keeps_the_last_capture(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            calls = []

            def child(command, **kwargs):
                calls.append(list(command))
                name = Path(command[command.index("--snap") + 1]).stem
                (output / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\nfixture")
                (output / f"{name}.json").write_text('{"elements": []}')
                return subprocess.CompletedProcess(command, 0, f"raw {len(calls)}", "")

            with patch("capture.subprocess.run", side_effect=child):
                with self.assertRaisesRegex(RuntimeError, "1 captures failed"):
                    capture_all(fixture_plan(output), output, workers=1)
            self.assertEqual(len(calls), len(READINESS_AT))
            self.assertEqual(
                [call[call.index("--at") + 1] for call in calls],
                list(READINESS_AT),
            )
            self.assertTrue((output / "mermaid.png").exists())
            self.assertTrue((output / "mermaid.json").exists())
            log = (output / "mermaid.log").read_text()
            for attempt, at in enumerate(READINESS_AT, 1):
                self.assertIn(f"attempt {attempt}/{len(READINESS_AT)} at {at}s", log)
                self.assertIn(f"raw {attempt}", log)
            self.assertIn("no visible figure 'Mermaid'", log)

    def test_process_failures_are_not_retried(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            calls = []

            def child(command, **kwargs):
                calls.append(list(command))
                return subprocess.CompletedProcess(command, 3, "child failure", "")

            with patch("capture.subprocess.run", side_effect=child):
                with self.assertRaisesRegex(RuntimeError, "1 captures failed"):
                    capture_all(fixture_plan(output), output, workers=1)
            self.assertEqual(len(calls), 1)
            log = (output / "mermaid.log").read_text()
            self.assertIn("child failure", log)
            self.assertNotIn("attempt 2/", log)

    def test_source_only_expectations_also_get_a_realtime_fallback(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            calls = []

            def child(command, **kwargs):
                calls.append(list(command))
                name = Path(command[command.index("--snap") + 1]).stem
                (output / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\nfixture")
                (output / f"{name}.json").write_text('{"elements": []}')
                return subprocess.CompletedProcess(command, 0, "raw", "")

            with patch("capture.subprocess.run", side_effect=child):
                with self.assertRaisesRegex(RuntimeError, "1 captures failed"):
                    capture_all(fixture_plan(output, "mermaid-fallback"), output, workers=1)
            self.assertEqual(len(calls), len(READINESS_AT))
            self.assertIn("--realtime", calls[-1])
            self.assertIn(
                "raw source block is missing",
                (output / "mermaid-fallback.log").read_text(),
            )

    def test_invalid_worker_counts_and_duplicate_names_fail_before_launch(self):
        with tempfile.TemporaryDirectory() as directory, patch("capture.subprocess.run") as run:
            for workers in (0, 5):
                with self.assertRaises(ValueError):
                    capture_all([], Path(directory), workers)
            with self.assertRaisesRegex(ValueError, "unique"):
                capture_all([("same", [], None, None)] * 2, Path(directory), 1)
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
