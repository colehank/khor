#!/usr/bin/env python3
"""Deterministic real-Host publication tests. The production binaries have no test hooks."""
import argparse
import json
from pathlib import Path
import shlex
import socket
from verify import Lab, wait_for, wire
from input_reservation import CASES, check_reservation
from exit_receipt import check as check_exit_receipt

MODES = ('publish-pause', 'publish-error', 'owner-close', *CASES,
         'exit-natural', 'exit-stop', 'exit-error', 'exit-capture')


def check(root, node, host, interposer, mode):
    if mode.startswith('exit-'):
        return check_exit_receipt(root, node, host, interposer, mode[5:])
    root.mkdir(mode=0o700)
    gate = root/'gate'
    wrapper = root/'host'
    # Only this private Host exec receives LD_PRELOAD. Node and the test runner do not.
    wrapper.write_text('#!/bin/sh\n' +
        'export LD_PRELOAD=' + shlex.quote(str(interposer)) + '\n' +
        'export KHOR_TEST_GATE=' + shlex.quote(str(gate)) + '\n' +
        'export KHOR_TEST_GATE_MODE=' + shlex.quote(mode) + '\n' +
        'export KHOR_TEST_GATE_SESSION="$1"\n' +
        'exec ' + shlex.quote(str(host)) + ' "$@"\n')
    wrapper.chmod(0o700)
    lab = Lab(root/'data', node, wrapper)
    lab.fixture_cleanup.allow_crash_exit = mode == 'reserve-crash'
    entered, release = Path(str(gate)+'.entered'), Path(str(gate)+'.release')
    try:
        lab.start()
        lab.ready()
        session = lab.create()
        if mode in CASES:
            elapsed = check_reservation(lab, session, gate, mode)
            print(json.dumps(dict(case=mode, passed=True, frozen_read_ms=elapsed)), flush=True)
            return
        target = lambda **extra: lab.target(session, **extra)
        command='test -z "$LD_PRELOAD$KHOR_TEST_GATE$KHOR_TEST_GATE_SESSION$KHOR_TEST_GATE_MODE" && printf x >> receipt-count\n'
        op = {'Input':target(request='1', bytes=list(command.encode()))}
        if mode == 'owner-close':
            assert lab.input(session,1,command)['state'] == 'delivered'
            wait_for(lambda:(lab.root/'receipt-count').exists())
            lab.call({'End':target()})
            wait_for(entered.exists)
            endpoint = json.loads((lab.root/'sessions'/session['id']/'session.json').read_text())['endpoint']
            with socket.socket() as probe:
                assert probe.connect_ex(('127.0.0.1', endpoint['port'])) != 0, 'Host listener still open'
            result = lab.call({'Receipt':target(request='1')})
            assert result['state'] == 'unknown', result
            release.touch()
            wait_for(lambda: not Path('/proc', str(session['host_pid'])).exists())
            # Reusing a historical port must not receive the stopped Host's credential.
            with socket.socket() as unrelated:
                unrelated.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
                unrelated.bind(('127.0.0.1',endpoint['port']))
                unrelated.listen()
                unrelated.setblocking(False)
                assert lab.call({'Receipt':target(request='1')})['state'] == 'delivered'
                try:
                    connection,_=unrelated.accept()
                except BlockingIOError:
                    pass
                else:
                    connection.close()
                    raise AssertionError('offline Receipt contacted a reused Host port')
        else:
            assert lab.call(op)['state'] == 'unknown'
            wait_for(entered.exists)
            # The disk file deliberately says delivered while its directory sync is paused.
            assert json.loads((lab.root/'sessions'/session['id']/'receipts'/'1').read_text())['state']=='delivered'
            receipt = lab.call({'Receipt':target(request='1')})
            assert receipt['state'] == 'unknown', f'{mode}: premature Receipt: {receipt}'
            assert lab.call(op)['state'] == 'unknown', 'same ID retry exposed uncommitted receipt'
            assert not wire(lab.endpoint(), {'Input':target(request='2',bytes=[])})['ok']
            assert lab.read(session)['exited'] is False
            release.touch()
            if mode == 'publish-pause':
                wait_for(lambda: lab.receipt_delivered(session,1))
                # Exactly one successor submission; no retry of busy and no added sleep.
                assert lab.input(session,2,'')['state'] == 'delivered'
                assert lab.call(op)['state'] == 'delivered'
            else:
                # The failed fsync must not turn its visible disk record into a live delivered
                # acknowledgment. Same-ID retries still cannot replay the PTY bytes.
                wait_for(lambda: Path(str(gate)+'.failed').exists())
                receipt=lab.call({'Receipt':target(request='1')})
                assert receipt['state']=='unknown', receipt
                assert lab.call(op)['state']=='unknown'
                assert lab.read(session)['exited'] is False
            wait_for(lambda:(lab.root/'receipt-count').exists())
            lab.call({'End':target()})
            wait_for(lambda: not Path('/proc',str(session['host_pid'])).exists())
            # Closed-host reconciliation explicitly synchronizes the surviving disk record.
            assert lab.call({'Receipt':target(request='1')})['state']=='delivered'
        assert (lab.root/'receipt-count').read_text()=='x', 'input replayed'
        print(json.dumps({'case':mode,'passed':True}))
    finally:
        release.touch()
        lab.cleanup()


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('node',type=Path)
    parser.add_argument('host',type=Path)
    parser.add_argument('interposer',type=Path)
    parser.add_argument('root',type=Path)
    parser.add_argument('--case',choices=MODES)
    args=parser.parse_args()
    args.root=args.root.resolve()
    args.root.mkdir(mode=0o700)
    for mode in ([args.case] if args.case else MODES):
        check(args.root/mode,args.node.resolve(),args.host.resolve(),args.interposer.resolve(),mode)


if __name__=='__main__':
    main()
