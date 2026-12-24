import subprocess
import unittest
from contextlib import redirect_stderr
from io import StringIO
from unittest.mock import patch

from verify_dmg import verify_dmg


BUSY = subprocess.CompletedProcess([], 1, stderr="hdiutil: verify failed - Resource temporarily unavailable\n")


@patch("verify_dmg.time.sleep")
@patch("verify_dmg.report_holders")
@patch("verify_dmg.subprocess.run")
class VerifyDmgTests(unittest.TestCase):
    def test_contention_outlasting_the_old_retry_window(self, run, holders, sleep):
        run.side_effect = [BUSY] * 4 + [subprocess.CompletedProcess([], 0, stderr="")]
        with redirect_stderr(StringIO()):
            verify_dmg("release.dmg")
        holders.assert_called_once_with("release.dmg")
        self.assertEqual(sleep.call_count, 4)
        for call in run.call_args_list:
            self.assertEqual(call.args[0], ["hdiutil", "verify", "-nocache", "release.dmg"])

    def test_persistent_contention_fails_after_bounded_backoff(self, run, holders, sleep):
        run.return_value = BUSY
        with redirect_stderr(StringIO()), self.assertRaisesRegex(SystemExit, "still busy"):
            verify_dmg("release.dmg")
        self.assertEqual(sum(call.args[0] for call in sleep.call_args_list), 31)
        self.assertEqual(holders.call_count, 2)

    def test_corruption_fails_immediately(self, run, holders, sleep):
        run.return_value = subprocess.CompletedProcess([], 1, stderr="hdiutil: verify failed - checksum mismatch\n")
        with redirect_stderr(StringIO()) as log, self.assertRaises(SystemExit):
            verify_dmg("release.dmg")
        self.assertIn("checksum mismatch", log.getvalue())
        sleep.assert_not_called()
        holders.assert_not_called()
