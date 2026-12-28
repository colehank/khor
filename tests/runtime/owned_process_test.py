#!/usr/bin/env python3
"""Real child/ps cleanup controls. Argument: a new private fixture directory."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
from types import SimpleNamespace

import owned_process

if not __debug__:
    raise RuntimeError('run without Python -O')

root = Path(sys.argv[1]).resolve()
root.mkdir(mode=0o700)
os.umask(0o077)
children = []
original_snapshot, original_os = owned_process.snapshot, owned_process.os
signals = []


def child(name):
    marker = str(root / name)
    process = subprocess.Popen(
        [sys.executable, '-c', 'import time; time.sleep(60)', marker],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        env={'HOME': str(root), 'PATH': '/usr/bin:/bin'},
    )
    children.append(process)
    # macOS can publish the child before its complete argv is visible through
    # `ps`. Retry the observation boundary briefly instead of turning that
    # scheduling race into a false ownership failure.
    deadline = time.monotonic() + 1
    fields = None
    while time.monotonic() < deadline:
        candidate = original_snapshot(process.pid)
        if candidate is not None and len(candidate) == 2 and marker in candidate[1]:
            fields = candidate
            break
        time.sleep(.02)
    assert fields is not None
    return process, marker, fields


def forbidden_signal(pid, sig):
    signals.append((pid, sig))
    raise AssertionError('cleanup signalled a mismatched process')


try:
    # Model the macOS observation boundary with a real, initially live child:
    # state was read before exit, while argv was read after exit. The following
    # checks must use real ps to establish disappearance/zombie before success.
    exited, marker, observed = child('exits-between-state-and-argv')
    exited.terminate()
    exited.wait(timeout=5)
    first = [[observed[0], '(process exited)']]
    owned_process.snapshot = lambda pid: first.pop() if first else original_snapshot(pid)
    owned_process.os = SimpleNamespace(kill=forbidden_signal)
    owned_process.stop_owned_process(exited.pid, marker, grace=0)
    assert not signals
    owned_process.snapshot = original_snapshot

    for name, initial_mismatch in [('unrelated-live', False), ('identity-returns-live', True)]:
        live, marker, observed = child(name)
        if initial_mismatch:
            first = [[observed[0], '(identity unavailable)']]
            owned_process.snapshot = lambda pid: first.pop() if first else original_snapshot(pid)
            expected = marker
        else:
            expected = str(root / 'different-owner')
        try:
            owned_process.stop_owned_process(live.pid, expected, grace=0)
        except RuntimeError as error:
            assert str(error) == 'refusing to signal unrelated Host'
        else:
            raise AssertionError('live mismatched process was accepted')
        assert live.poll() is None and not signals
        owned_process.snapshot = original_snapshot

    owned_process.os = original_os
    ours, marker, _ = child('owned-live')
    owned_process.stop_owned_process(ours.pid, marker, grace=0)
    assert ours.wait(timeout=5) < 0
finally:
    owned_process.snapshot, owned_process.os = original_snapshot, original_os
    for process in children:
        if process.poll() is None:
            process.terminate()
        process.wait(timeout=5)

print(json.dumps({'passed': True, 'positive_exit_recheck': True, 'live_mismatch_refused': True,
                  'identity_return_is_not_exit': True, 'owned_signal_and_reap': True}))
