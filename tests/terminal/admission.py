#!/usr/bin/env python3
"""Real QUIC/PTY: slow receipt publication must not prematurely reject a successor."""
import json
import fcntl
import os
from pathlib import Path
import select
import shlex
import signal
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('acceptance requires Python without -O')
peer, node, host, interposer = [str(Path(x).resolve()) for x in sys.argv[1:5]]
root = Path(sys.argv[5]).resolve(); root.mkdir(mode=0o700); os.umask(0o077)
children, buffers, sessions, releases, passed = [], {}, [], [], []

def launch(binary, *args):
    log = (root / f'process-{len(children)}.stderr').open('wb')
    p = subprocess.Popen([binary, *map(str, args)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
    log.close(); children.append(p); buffers[p.pid] = b''; return p

def receive(p, within=7):
    end = time.monotonic() + within
    while b'\n' not in buffers[p.pid]:
        remaining = end-time.monotonic()
        if remaining <= 0 or not select.select([p.stdout], [], [], remaining)[0]: raise TimeoutError('CLI reply missing')
        data = os.read(p.stdout.fileno(), 262144)
        if not data: raise RuntimeError(f'CLI closed: {p.wait(timeout=5)}')
        buffers[p.pid] += data
    line, buffers[p.pid] = buffers[p.pid].split(b'\n', 1); return json.loads(line)

def send(p, value): p.stdin.write((json.dumps(value)+'\n').encode()); p.stdin.flush()
def act(p, value): send(p, value); return receive(p)

def run(binary, *args):
    result = subprocess.run([binary, *map(str, args)], capture_output=True, timeout=10)
    assert result.returncode == 0, result.stderr.decode()
    return [json.loads(line) for line in result.stdout.splitlines()]

def wait(fn, within=5):
    end = time.monotonic()+within
    while time.monotonic() < end:
        if fn(): return
        time.sleep(.01)
    raise TimeoutError('fixture did not reach expected state')

def readable(p, cursor):
    started = time.monotonic()
    result = act(p, {'op':'read','cursor':cursor})
    assert result['ok'] and 'input_ready' not in result['value'], result
    assert time.monotonic()-started < 1, 'readonly view blocked by capacity wait'
    return result

def denied_or_closed(p):
    try: assert not receive(p)['ok']
    except RuntimeError: assert p.wait(timeout=5) != 0

try:
    for case in ['release', 'revoke', 'takeover', 'timeout', 'lock-timeout']:
        lab = root/case; lab.mkdir(mode=0o700)
        gate = lab/'gate'; release = Path(str(gate)+'.release'); releases.append(release)
        wrapper = lab/'host'
        wrapper.write_text('#!/bin/sh\nexport LD_PRELOAD='+shlex.quote(interposer)+'\nexport KHOR_TEST_GATE='+shlex.quote(str(gate))+'\nexport KHOR_TEST_GATE_MODE=publish-pause\nexport KHOR_TEST_GATE_SESSION="$1"\nexec '+shlex.quote(host)+' "$@"\n')
        wrapper.chmod(0o700)
        runtime = lab/'runtime'; runtime.mkdir(mode=0o700)
        launch(node, 'serve', runtime, wrapper); wait(lambda:(runtime/'node.json').exists())
        created = run(node, 'request', runtime, json.dumps({'Create':{'request':'admission','cwd':str(lab),'program':'/bin/sh','args':['-i']}}))[0]
        assert created['ok']; session = created['value']; sessions.append((runtime, session))
        caller, owner, observer = [lab/name for name in ['caller','owner','observer']]
        aid, bid, cid = [run(peer,'init',d)[0]['id'] for d in [caller,owner,observer]]
        for directory, target in [(caller,bid),(owner,aid),(observer,bid),(owner,cid)]: run(peer,'pair',directory,target)
        server = launch(peer,'serve-terminal',owner,'127.0.0.1:0',runtime); address = receive(server)['addresses'][0]
        run(peer,'grant-terminal',owner,runtime,aid,session['id'],'write')
        run(peer,'grant-terminal',owner,runtime,cid,session['id'],'read')
        def view(directory=caller, mode='read', attachment='writer', target=None):
            target = target or session
            p = launch(peer,'terminal',directory,'127.0.0.1:0',bid,address,target['id'],target['generation'],attachment,mode)
            assert receive(p)['ok']; return p
        writer = view(mode='write'); reader = view(observer, attachment='reader')
        # Hold the actual kernel lock, then release it without resending Read.
        with (owner/f"terminal-{session['id']}.lock").open('r+') as locked:
            fcntl.flock(locked, fcntl.LOCK_EX)
            send(reader, {'op':'read','cursor':0})
            assert not select.select([reader.stdout],[],[],.06)[0], 'contended Read was prematurely rejected'
            fcntl.flock(locked, fcntl.LOCK_UN)
            assert receive(reader)['ok'], 'first Read failed after short lock contention'
        if case == 'release':
            second = run(node,'request',runtime,json.dumps({'Create':{'request':'other','cwd':str(lab),'program':'/bin/sh','args':['-i']}}))[0]
            assert second['ok']; second = second['value']; sessions.append((runtime,second))
            run(peer,'grant-terminal',owner,runtime,aid,second['id'],'write')
            independent = view(mode='write',target=second)
            assert act(independent,{'op':'input','request':'9','bytes':list(b':\n')})['ok']
        counter = lab/'counter'
        command = lambda letter: list(f"printf {letter} >> '{counter}'\n".encode())
        if case == 'lock-timeout':
            with (owner/f"terminal-{session['id']}.lock").open('r+') as locked:
                fcntl.flock(locked, fcntl.LOCK_EX)
                started = time.monotonic(); send(writer,{'op':'input','request':'1','bytes':command('A')})
                denied_or_closed(writer)
                assert time.monotonic()-started < 6.5
            time.sleep(.15)
            assert not counter.exists() and not (runtime/'sessions'/session['id']/'receipts'/'1').exists(), 'timed-out lock waiter dispatched Input'
            readable(reader, 0)
            passed.append(case); continue
        first = act(writer,{'op':'input','request':'1','bytes':command('A')})
        assert first['ok'] and first['value']['state'] == 'unknown'
        wait(lambda:Path(str(gate)+'.entered').exists() and counter.exists() and counter.read_bytes()==b'A')
        started = time.monotonic(); send(writer,{'op':'input','request':'2','bytes':command('B')})
        assert not select.select([writer.stdout],[],[],.25)[0], 'successor prematurely rejected while prior publication is busy'
        assert counter.read_bytes() == b'A'
        assert not (runtime/'sessions'/session['id']/'receipts'/'2').exists(), 'successor was dispatched early'
        readable(reader, 0)
        readable(reader, 2**64-1)
        if case == 'release':
            # Preserve existing receipt permissions. Another authorized writer
            # and the trusted local administrator remain independent of waiting.
            receipt = run(node,'request',runtime,json.dumps({'Receipt':{'session':session['id'],'generation':session['generation'],'request':'1'}}))[0]
            assert receipt['ok'] and receipt['value']['state']=='unknown'
            assert act(independent,{'op':'receipt','request':'9'})['ok'], 'unrelated receipt blocked by capacity wait'
            release.touch(); result = receive(writer)
            assert result['ok']; wait(lambda:counter.read_bytes()==b'AB')
            assert act(writer,{'op':'receipt','request':'2'})['ok']
        elif case == 'revoke':
            before = time.monotonic(); run(peer,'revoke-terminal',owner,aid,session['id'])
            assert time.monotonic()-before < 1, 'capacity polling held the session authorization lock'
            denied_or_closed(writer); release.touch()
        elif case == 'takeover':
            replacement = view(mode='resume'); denied_or_closed(writer)
            release.touch()
            result = act(replacement,{'op':'input','request':'3','bytes':command('C')})
            assert result['ok']; wait(lambda:counter.read_bytes()==b'AC')
        else:
            denied_or_closed(writer); assert time.monotonic()-started < 6.5
            release.touch()
        wait(lambda:json.loads((runtime/'sessions'/session['id']/'receipts'/'1').read_text())['state']=='delivered')
        time.sleep(.15)
        assert counter.read_bytes() == (b'AB' if case=='release' else b'AC' if case=='takeover' else b'A'), 'late, replayed, or unauthorized input'
        if case != 'release':
            assert not (runtime/'sessions'/session['id']/'receipts'/'2').exists(), 'expired successor reserved a late receipt'
        assert act(reader,{'op':'read','cursor':0})['ok']
        passed.append(case)
    report = {'passed':True,'cases':passed,'scope':'real QUIC/PTY with deterministic receipt-directory fsync pause; no Input replay'}
    (root/'result.json').write_text(json.dumps(report,indent=2)+'\n'); print(json.dumps(report))
finally:
    for release in releases: release.touch()
    for runtime, session in sessions:
        try: run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
        except Exception: pass
    for p in children:
        if p.poll() is None: p.kill(); p.wait(timeout=5)
