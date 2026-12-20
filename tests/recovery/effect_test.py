#!/usr/bin/env python3
"""Open is not write: an empty counter is not evidence of a PTY effect."""
import concurrent.futures
from pathlib import Path
import tempfile
import threading
import time
import unittest
from effect import wait_for_effect

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')


class EffectObservation(unittest.TestCase):
    def test_open_before_write_keeps_waiting_for_the_single_effect(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'counter'
            with path.open('wb') as shell:
                observed = threading.Event()

                class ObservedPath:
                    def exists(self):
                        return path.exists()

                    def read_bytes(self):
                        value = path.read_bytes()
                        observed.set()
                        return value

                self.assertTrue(path.exists())
                self.assertEqual(path.read_bytes(), b'')
                with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                    future = pool.submit(wait_for_effect, ObservedPath(), b'X', 2)
                    self.assertTrue(observed.wait(1))
                    try:
                        with self.assertRaises(concurrent.futures.TimeoutError):
                            future.result(timeout=.03)
                    finally:
                        shell.write(b'X')
                        shell.flush()
                    future.result(timeout=1)
                self.assertEqual(path.read_bytes(), b'X')

    def test_empty_and_missing_file_share_the_original_bounded_wait(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'counter'
            for empty in [False, True]:
                if empty:
                    path.write_bytes(b'')
                started = time.monotonic()
                with self.assertRaises(TimeoutError):
                    wait_for_effect(path, within=.03)
                self.assertLess(time.monotonic() - started, .3)

    def test_wrong_or_repeated_effect_is_rejected_instead_of_waited_away(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'counter'
            for contents in [b'Y', b'XX', b'XY']:
                path.write_bytes(contents)
                with self.assertRaises(AssertionError):
                    wait_for_effect(path, within=.3)

    def test_expired_budget_does_not_accept_even_a_completed_effect(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'counter'
            path.write_bytes(b'X')
            with self.assertRaises(TimeoutError):
                wait_for_effect(path, within=0)


if __name__ == '__main__':
    unittest.main()
