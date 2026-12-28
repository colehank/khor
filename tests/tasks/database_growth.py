#!/usr/bin/env python3
"""Separate redb growth observation. Never replay the submission or accept unknown."""
import argparse
import concurrent.futures
import json
from pathlib import Path
import sys
import tempfile
import time

sys.dont_write_bytecode = True
from delegation import Lab, wait
from delegation_boundaries import check_probe_backend, gate_control
sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'runtime'))
from verify import Lab as Runtime, wait_for


def verify(args):
    check_probe_backend()
    args.root.mkdir(mode=0o700, parents=True, exist_ok=True)
    gate_control(args.root, args.gate)
    with tempfile.TemporaryDirectory(dir=args.root) as parent:
        terminal = Runtime(Path(parent)/'local', args.node, args.host)
        lab = Lab(args.route, args.task, args.root, args.gate)
        try:
            terminal.start()
            terminal.ready()
            shell = terminal.create()
            lab.restart('b', 'growth')
            token = 'grow-once'
            request = {'op':'lookup', 'request':token}
            assert lab.ok(request) is None
            submit = {'op':'submit', 'request':token, 'store':lab.generation, 'definition':{
                'goal':'one bounded local growth probe', 'input':{'bytes':[255]*16384, 'source':None},
                'execution':None}}
            # One transaction on an empty store, large enough to grow its
            # initial extent. Observe the actual length change as well.
            db = lab.homes['b']/'tasks'/'tasks.redb'
            before = db.stat().st_size
            (lab.root/'commit.armed').touch(mode=0o600)
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                creation = pool.submit(lab.ok, submit)
                try:
                    wait(lambda:(lab.root/'commit.entered').exists(), 'database did not grow', 5)
                    after = db.stat().st_size
                    assert after > before
                    start = time.monotonic()
                    reader = pool.submit(lab.ok, request)
                    # Unlike commit, grow holds the read snapshot mutex during
                    # sync. Exercise a local PTY on the same machine before release.
                    assert terminal.input(shell, 1, "printf 'CONT-%s\\n' ROL\n")['state'] == 'delivered'
                    terminal.until_text(shell, 'CONT-ROL')
                    interactive = time.monotonic() - start
                    time.sleep(max(0, 1 - interactive))
                    assert not reader.done(), 'lookup did not overlap the suspended grow'
                    assert not creation.done(), 'grow unexpectedly returned'
                finally:
                    (lab.root/'commit.release').touch(mode=0o600)
                accepted = creation.result(timeout=8)
                observed = reader.result(timeout=8)
                elapsed = time.monotonic() - start
            assert accepted['applied']
            # A concurrent read may have captured the still-absent snapshot.
            # Re-check exactly the original request after the writer completes.
            if observed is None:
                observed = lab.ok(request)
            assert observed == accepted['progress']
            assert terminal.receipt_delivered(shell, 1)
            result = dict(growth_bytes=after-before, lookup_ms=round(elapsed*1000),
                          local_input_and_read_ms=round(interactive*1000),
                          submissions=1, original_lookup_confirmed=True)
        finally:
            lab.close()
            terminal.cleanup()
            for session in terminal.sessions:
                final = terminal.root/'sessions'/session['id']/'final.json'
                wait_for(lambda: final.is_file() and not Path('/proc', str(session['host_pid'])).exists())
    print(json.dumps(result))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('run without -O')
    parser = argparse.ArgumentParser()
    for name in ('route', 'task', 'node', 'host', 'gate', 'root'):
        parser.add_argument('--'+name, type=lambda p:Path(p).resolve(), required=True)
    verify(parser.parse_args())
