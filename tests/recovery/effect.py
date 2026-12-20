"""Observe the fixture's Shell side effect; never dispatch or repeat input."""
import time


def wait_for_effect(path, expected=b'X', within=8):
    deadline = time.monotonic() + within
    while time.monotonic() < deadline:
        if path.exists():
            contents = path.read_bytes()
            # Shell redirection opens/creates the file before printf writes.
            # Only absence of bytes may wait; incorrect or repeated bytes fail.
            if contents:
                assert contents == expected, 'unexpected or repeated Shell side effect'
                return
        time.sleep(min(.01, max(0, deadline - time.monotonic())))
    raise TimeoutError('Shell side effect missing')
