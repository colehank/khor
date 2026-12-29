"""Cleanup safety regression. No windows, subprocesses, signals, or user data."""
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch
import task_context_gui as driver


class CleanupTests(unittest.TestCase):
    def exercise(self, rows):
        window = driver.Window.__new__(driver.Window)
        window.pid = 123
        window.report = Path('/owned-test/report.json')
        window.read = lambda: {}
        now = [0.0]
        snapshots = iter(rows)
        last = [rows[-1]]

        def inspect(*args, **kwargs):
            try:
                last[0] = next(snapshots)
            except StopIteration:
                pass
            code, text = last[0]
            return subprocess.CompletedProcess(args, code, text)

        def advance(seconds):
            now[0] += seconds

        with patch.object(driver.subprocess, 'run', side_effect=inspect), \
             patch.object(driver.time, 'monotonic', side_effect=lambda: now[0]), \
             patch.object(driver.time, 'sleep', side_effect=advance), \
             patch.object(driver.os, 'kill') as kill:
            error = None
            try:
                window.close()
            except Exception as exc:
                error = exc
            return error, kill.call_count

    def test_only_owned_identity_is_signalled_once(self):
        error, count = self.exercise([(0, 'R khor-desktop --acceptance-report /owned-test/report.json'),
                                      (0, 'R'), (1, '')])
        self.assertIsNone(error)
        self.assertEqual(count, 1)

    def test_unrelated_and_persistent_ambiguity_fail_closed(self):
        for row in [(0, 'R /bin/other'), (0, ''), (0, 'R (khor-desktop)'), (2, '')]:
            with self.subTest(row=row):
                error, count = self.exercise([row])
                self.assertIsNotNone(error)
                self.assertEqual(count, 0)

    def test_already_gone_and_zombie_need_no_signal(self):
        for row in [(1, ''), (0, 'Z (khor-desktop)')]:
            error, count = self.exercise([row])
            self.assertIsNone(error)
            self.assertEqual(count, 0)

    def test_replaced_pid_is_not_signalled(self):
        error, count = self.exercise([(0, 'R'), (0, 'R /bin/other'), (1, '')])
        self.assertIsInstance(error, RuntimeError)
        self.assertEqual(count, 0)


if __name__ == '__main__':
    unittest.main()
