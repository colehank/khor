#!/usr/bin/env python3
"""Real shell exit while its sole input's delivered record is not yet durable."""
import argparse
import errno
import json
import os
from pathlib import Path
import shlex
import time
from verify import Lab, wait_for, wire
from write_receipt import submit_once


def check(root, node, host, interposer, case):
    root.mkdir(mode=0o700)
    gate = root/'gate'
    release = Path(str(gate)+'.release')
    capture_gate = root/'capture'
    capture_release = Path(str(capture_gate)+'.release')
    wrapper = root/'host'
    mode = 'publish-file-error' if case == 'error' else 'publish-file-pause'
    wrapper.write_text('#!/bin/sh\n' +
        'export LD_PRELOAD=' + shlex.quote(str(interposer)) + '\n' +
        'export KHOR_TEST_GATE=' + shlex.quote(str(gate)) + '\n' +
        'export KHOR_TEST_GATE_MODE=' + shlex.quote(mode) + '\n' +
        ('export KHOR_TEST_CAPTURE_GATE=' + shlex.quote(str(capture_gate)) + '\n' if case == 'capture' else '') +
        'export KHOR_TEST_GATE_SESSION="$1"\n' +
        'exec ' + shlex.quote(str(host)) + ' "$@"\n')
    wrapper.chmod(0o700)
    lab = Lab(root/'data', node, wrapper)
    fifo = root/'exit'
    os.mkfifo(fifo, 0o600)
    queries = [0]
    started = time.monotonic()
    result = dict(case=case, passed=False)
    try:
        lab.start()
        lab.ready()
        session = lab.create()
        target = lambda **extra: lab.target(session, **extra)
        marker = 'CAPTURE_TAIL' if case == 'capture' else 'TAIL'
        command = ('test -z "$LD_PRELOAD$KHOR_TEST_GATE$KHOR_TEST_GATE_SESSION$KHOR_TEST_GATE_MODE$KHOR_TEST_CAPTURE_GATE" && ' +
                   ("head -c 32768 /dev/zero | tr '\\000' z; " if case == 'capture' else '') +
                   "printf '\\n" + marker + "\\n'; read finished < " + shlex.quote(str(fifo)) + '; exit\n')
        operation = {'Input': target(request='1', bytes=list(command.encode()))}
        assert lab.call(operation)['state'] == 'unknown'
        wait_for(Path(str(gate)+'.entered').exists)
        if case == 'capture':
            wait_for(Path(str(capture_gate)+'.entered').exists)
        record = lab.root/'sessions'/session['id']/'receipts'/'1'
        assert json.loads(record.read_text())['state'] == 'unknown'
        queries[0] += 1
        assert lab.call({'Receipt': target(request='1')})['state'] == 'unknown'
        def open_fifo():
            try:
                return os.open(fifo, os.O_WRONLY | os.O_NONBLOCK)
            except OSError as error:
                if error.errno != errno.ENXIO:
                    raise
                return None
        # fd zero is valid, so retain it separately from wait_for's boolean result.
        opened = []
        def unblock():
            fd = open_fifo()
            if fd is None:
                return False
            opened.append(fd)
            return True
        wait_for(unblock)
        os.write(opened[0], b'finish\n')
        os.close(opened[0])
        wait_for(lambda: not Path('/proc', str(session['shell_pid'])).exists())
        if case == 'capture':
            pending = lab.read(session)
            assert pending['exited'] is False, 'final PTY bytes have not reached capture yet'
            assert b'\nCAPTURE_TAIL\n' not in bytes(pending['bytes']).replace(b'\r\n', b'\n')
            capture_release.touch()
        # Observe business exit, not just disappearance of the child PID: the
        # waiter must have consumed exit before we release receipt publication.
        def observed_exit():
            reply = wire(lab.endpoint(), {'Read': target(cursor=2**64-1)})
            if (record.parent.parent/'final.json').exists():
                return not Path('/proc', str(session['host_pid'])).exists()
            if reply['ok']:
                if reply['value']['exited']:
                    assert reply['value']['input_ready'] is False, reply
                    return True
                return False
            # During the buggy teardown Node can see the listener disappear
            # before final.json is installed. Only that explicit unavailable
            # outcome permits this read-only final-snapshot observation.
            assert reply['value']['state'] == 'unavailable' and reply['value']['operation'] == 'read', reply
            return False
        wait_for(observed_exit)
        if case == 'capture':
            cursor, chunks = 0, []
            deadline = time.monotonic() + 8
            while True:
                reply = wire(lab.endpoint(), {'Read': target(cursor=cursor)}, deadline=deadline)
                assert reply['ok'] and time.monotonic() < deadline, reply
                output = reply['value']
                chunks.append(bytes(output['bytes']))
                assert output['next'] > cursor, 'final stream made no progress'
                cursor = output['next']
                if output['exited']:
                    break
            assert len(chunks) >= 3, 'exercise more than one bounded output block'
            assert b''.join(chunks).replace(b'\r\n', b'\n').count(b'\nCAPTURE_TAIL\n') == 1
            result['final_blocks'] = len(chunks)
        retained = Path('/proc', str(session['host_pid'])).exists()
        result['retained_while_pending'] = retained
        if retained:
            assert not wire(lab.endpoint(), {'Input': target(request='2', bytes=[])})['ok']
        assert json.loads(record.read_text())['state'] == 'unknown'
        if case == 'stop':
            # Explicit termination must not join a writer stuck in fsync.
            stop_deadline = time.monotonic() + 8
            reply = wire(lab.endpoint(), {'End': target()}, deadline=stop_deadline)
            assert reply['ok'], reply
            wait_for(lambda: not Path('/proc', str(session['host_pid'])).exists(),
                     timeout=max(0, stop_deadline-time.monotonic()))
            assert time.monotonic() < stop_deadline
            result['stop_ms'] = round((8-(stop_deadline-time.monotonic()))*1000, 2)
        else:
            release.touch()
        if case in ('natural', 'capture'):
            def query(action, deadline):
                assert 'Receipt' in action, 'original input must never be replayed'
                queries[0] += 1
                return wire(lab.endpoint(), action, deadline=deadline)
            assert submit_once(query, operation, lab.sessions.append, receipt_only=True)['state'] == 'delivered'
        elif case == 'error':
            wait_for(Path(str(gate)+'.failed').exists)
        wait_for(lambda: not Path('/proc', str(session['host_pid'])).exists())
        assert retained, 'Host exited before its pending write settled'
        assert not Path(str(gate)+'.expired').exists(), 'filesystem barrier expired instead of being released'
        expected = 'delivered' if case in ('natural', 'capture') else 'unknown'
        assert lab.call({'Receipt': target(request='1')})['state'] == expected
        final = json.loads((record.parent.parent/'final.json').read_text())
        assert final['exited'] is True
        if case == 'capture':
            # The Host is gone. A new reader must be able to drain the same
            # tail from Node's final.json without stopping at the first block.
            cursor, persisted = final['start'], []
            while cursor < final['next']:
                part = lab.read(session, cursor)
                assert not part['gap'] and part['start'] == cursor
                assert cursor < part['next'] <= final['next']
                assert part['exited'] == (part['next'] == final['next']), 'premature persisted EOF'
                persisted.append(bytes(part['bytes']))
                cursor = part['next']
            assert len(persisted) >= 3 and b''.join(persisted) == b''.join(chunks)
            result['persisted_blocks'] = len(persisted)
        output = lab.read(session, max(0, final['next']-128))
        # PTY echo also includes the source command; the standalone output is unique.
        assert bytes(output['bytes']).replace(b'\r\n', b'\n').count(('\n'+marker+'\n').encode()) == 1, output
        assert output['exited'] is True
        assert sorted(p.name for p in record.parent.iterdir() if not p.name.endswith('.new')) == ['1']
        result.update(passed=True, receipt_queries=queries[0], elapsed_ms=round((time.monotonic()-started)*1000, 2))
        print(json.dumps(result), flush=True)
    finally:
        release.touch()
        capture_release.touch()
        (root/'result.json').write_text(json.dumps(result)+'\n')
        lab.cleanup()


def main():
    parser = argparse.ArgumentParser()
    for name in ('node', 'host', 'interposer', 'root'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--case', choices=('natural', 'stop', 'error', 'capture'))
    args = parser.parse_args()
    args.root.mkdir(mode=0o700)
    for case in ([args.case] if args.case else ('natural', 'stop', 'error', 'capture')):
        check(args.root.resolve()/case, args.node.resolve(), args.host.resolve(), args.interposer.resolve(), case)


if __name__ == '__main__':
    main()
