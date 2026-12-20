"""Strict cleanup for processes created by the Runtime fixtures."""
import os
import signal
import subprocess
import time


def snapshot(pid):
    result = subprocess.run(
        ['ps', '-ww', '-p', str(pid), '-o', 'stat=', '-o', 'command='],
        capture_output=True, text=True, timeout=3,
    )
    if result.returncode == 1 and not result.stdout.strip():
        return None
    result.check_returncode()
    fields = result.stdout.strip().split(None, 1)
    if fields and fields[0].startswith('Z'):
        return None
    return fields


def stop_owned_process(pid, marker, grace=10):
    deadline = time.monotonic() + grace
    signalled = False
    while True:
        fields = snapshot(pid)
        if fields is None:
            return
        if len(fields) != 2 or marker not in fields[1]:
            # macOS can expose an exiting process without its original argv.
            # Only positive exit evidence resolves that mismatch. Never signal
            # the mismatched PID, even if it becomes recognisable again.
            exit_deadline = time.monotonic() + 1
            while time.monotonic() < exit_deadline:
                if snapshot(pid) is None:
                    return
                time.sleep(.02)
            raise RuntimeError('refusing to signal unrelated Host')
        if time.monotonic() > deadline:
            if signalled:
                raise TimeoutError('owned Host cleanup')
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                return
            signalled = True
            deadline = time.monotonic() + 5
        time.sleep(.02)
