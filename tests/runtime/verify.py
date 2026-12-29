#!/usr/bin/env python3
"""Real Unix process/PTY checks; all resources stay beneath the supplied private root."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import signal
import socket
import struct
import subprocess
import sys
import time
from write_receipt import controls, submit_once
from fixture_cleanup import FixtureCleanup, require_cleanup


def wire(endpoint, op, version=1, cookie=None, discard=False, deadline=None):
    def timeout():
        if deadline is None:
            return 4
        left = deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("lab deadline before wire operation")
        return min(left, 4)
    data = json.dumps(dict(version=version, cookie=endpoint['cookie'] if cookie is None else cookie, op=op)).encode()
    with socket.create_connection(('127.0.0.1', endpoint['port']), timeout=timeout()) as sock:
        if deadline is not None:
            sock.settimeout(timeout())
        sock.sendall(struct.pack('!I', len(data)) + data)
        if discard:
            return
        def exact(n):
            result = b''
            while len(result) < n:
                if deadline is not None:
                    sock.settimeout(timeout())
                chunk = sock.recv(n-len(result))
                if not chunk:
                    raise RuntimeError('unexpected EOF')
                result += chunk
            return result
        return json.loads(exact(struct.unpack('!I', exact(4))[0]))


def wait_for(fn, timeout=8):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            value = fn()
            if value:
                return value
        except (OSError, ValueError):
            pass
        time.sleep(.02)
    raise AssertionError('condition timed out')


class Lab:
    def __init__(self, root, node, host):
        self.root, self.node, self.host = root, str(node.resolve()), str(host.resolve())
        self.processes, self.sessions = [], []
        root.mkdir(mode=0o700)
        self.fixture_cleanup=FixtureCleanup(root,self.node,self.host)

    def start(self, directory=None, binary=None):
        directory = directory or self.root
        process = subprocess.Popen([binary or self.node, 'serve', str(directory), self.host], start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        self.processes.append(process)
        return process

    def endpoint(self, directory=None):
        return json.loads(((directory or self.root)/'node.json').read_text())

    def ready(self, directory=None):
        return wait_for(lambda: wire(self.endpoint(directory), 'Ping')['ok'])

    def call(self, op):
        response = wire(self.endpoint(), op)
        assert response['ok'], response
        return response['value']

    def write(self, op):
        if 'Create' in op:self.fixture_cleanup.register(op['Create'])
        endpoint = self.endpoint()
        return submit_once(lambda action, end: wire(endpoint, action, deadline=end),
                           op, self.sessions.append)

    def create(self, request='create', program='/bin/sh', args=None):
        return self.write({'Create':dict(request=request, cwd=str(self.root), program=program, args=args or [])})

    @staticmethod
    def target(session, **extra):
        return dict(session=session['id'], generation=session['generation'], **extra)

    def read(self, session, cursor=0):
        return self.call({'Read':self.target(session, cursor=cursor)})

    def input(self, session, sequence, text, discard=False):
        op = {'Input':self.target(session, request=str(sequence), bytes=list(text.encode()))}
        if discard:
            return wire(self.endpoint(), op, discard=True)
        return self.write(op)

    def confirm_discarded_input(self, session, sequence, text):
        endpoint = self.endpoint()
        target = self.target(session, request=str(sequence))
        def receipt(action, deadline):
            assert action == {"Receipt": target}
            return wire(endpoint, action, deadline=deadline)
        return submit_once(receipt, {"Input": dict(target, bytes=list(text.encode()))},
                           self.sessions.append, receipt_only=True)

    def receipt_delivered(self,session,sequence):
        result=self.call({'Receipt':self.target(session,request=str(sequence))})
        return result if result['state']=='delivered' else None

    def until_text(self, session, expected, cursor=0):
        def probe():
            value = self.read(session, cursor)
            return value if expected.encode() in bytes(value['bytes']) else None
        return wait_for(probe)

    def cleanup(self):
        primary=sys.exc_info()[0] is not None
        failures=[]
        # Always reap owned Node handles, even if the original Create/End failed.
        for process in self.processes:
            try:
                if process.poll() is None:process.terminate()
                try:process.wait(timeout=4)
                except subprocess.TimeoutExpired:process.kill();process.wait(timeout=2)
            except Exception as error:failures.append(type(error).__name__)
        report=self.fixture_cleanup.cleanup()
        report['failures'].extend(failures)
        self.fixture_cleanup.publish(report,self.root/'fixture-cleanup.json')
        if not primary:require_cleanup(report)


def check_session_lookup(lab, session):
    # Warm the successful path before each rejection. Even retained output
    # must not be served from a previous authorization or a different record.
    endpoint = lab.endpoint()
    sessions = lab.root / "sessions"
    directory = sessions / session["id"]
    record = directory / "session.json"
    read = {"Read": lab.target(session, cursor=0)}

    def denied(reason):
        for op in (read, {"History": {"session": session["id"]}}):
            reply = wire(endpoint, op)
            assert not reply["ok"] and isinstance(reply["value"], str) and reason in reply["value"], (
                "expected an explicit session lookup rejection", reason)

    assert wire(endpoint, read)["ok"]
    for path in (lab.root, sessions, directory, record):
        mode = path.stat().st_mode & 0o777
        reason = "unsafe or oversized record" if path == record else "data directory must be owned"
        try:
            path.chmod(mode | 0o040)
            denied(reason)
        finally:
            path.chmod(mode)
        assert wire(endpoint, read)["ok"]
        if path == lab.root:
            continue  # Never move a lab outside its caller-selected root.
        moved = path.with_name(path.name + "-private")
        path.rename(moved)
        try:
            path.symlink_to(moved.name)
            assert path.resolve() == moved.resolve()
            denied(reason)
        finally:
            if path.is_symlink():
                path.unlink()
            moved.rename(path)
        assert wire(endpoint, read)["ok"]
    saved = record.read_bytes()
    try:
        for change in ({"id": "other-session"}, {"generation": ""}):
            record.write_text(json.dumps(dict(json.loads(saved), **change)))
            denied("recorded session identity mismatch")
    finally:
        record.write_bytes(saved)
    stale = wire(endpoint, {"Read": dict(lab.target(session, cursor=0), generation="stale")})
    assert not stale["ok"] and "wrong generation" in stale["value"]
    assert wire(endpoint, read)["ok"]


def verify(lab, alternate):
    controls()
    # A truly absent directory is created safely by concurrent first clients.
    cold=lab.root/'cold'
    cold_processes=[lab.start(cold) for _ in range(4)]
    lab.ready(cold)
    wait_for(lambda:sum(p.poll() is None for p in cold_processes)==1)
    assert all(p.poll() is None or p.returncode==0 for p in cold_processes)
    # Cold contention, stale lock contents, shared node and independent directory.
    (lab.root/'node.lock').write_text('stale pid 999999999')
    (lab.root/'node.lock').chmod(0o600)
    processes = [lab.start() for _ in range(6)]
    lab.ready()
    time.sleep(.4)
    assert sum(p.poll() is None for p in processes) == 1
    original = lab.endpoint()
    owner = next(p for p in processes if p.poll() is None)
    other = lab.root/'other'
    other.mkdir(mode=0o700)
    lab.start(other)
    lab.ready(other)
    assert lab.endpoint(other)['pid'] != original['pid']
    assert not wire(original, 'Ping', cookie='invalid')['ok']
    assert not wire(original, 'Ping', version=999)['ok']
    assert wire(original, 'Ping')['ok']
    before = len(list((lab.root/'sessions').iterdir()))
    missing = wire(original, {'History':{'session':'missing'}})
    assert not missing['ok'] and len(list((lab.root/'sessions').iterdir())) == before
    # A partial malicious client cannot stall an unrelated request.
    with socket.create_connection(('127.0.0.1', original['port'])) as slow:
        slow.sendall(b'\0')
        started = time.monotonic()
        assert wire(original, 'Ping')['ok']
        assert time.monotonic()-started < 1
    session = lab.create()
    same = lab.create()
    assert same == session
    bad = wire(original, {'Create':dict(request='create', cwd=str(lab.root), program='/bin/false', args=[])})
    assert not bad['ok']
    lab.input(session, 1, "test -t 0 && printf 'PTY-OK\\n'\n")
    lab.until_text(session, 'PTY-OK\r\n')
    cursor = lab.read(session)['next']
    # The effect can be visible before the final receipt directory fsync.
    # Losing the reply must trigger only a read of the original receipt.
    command = "printf x >> count; printf 'ONCE-DONE\\n'\n"
    lab.input(session, 2, command, discard=True)
    wait_for(lambda: (lab.root/'count').exists())
    receipt = lab.confirm_discarded_input(session, 2, command)
    assert receipt['state'] == 'delivered'
    # Separate idempotency control, only after the first write was confirmed.
    lab.input(session, 2, command)
    lab.until_text(session, 'ONCE-DONE\r\n', cursor)
    assert (lab.root/'count').read_text() == 'x'
    assert not wire(original, {'Input':lab.target(session, request='2', bytes=[120])})['ok']
    assert not wire(original, {'Input':dict(session=session['id'], generation='wrong', request='3', bytes=[120])})['ok']
    # All clients close, Node dies; host and Shell continue with identical identities.
    owner.kill()
    owner.wait()
    os.kill(session['host_pid'], 0)
    os.kill(session['shell_pid'], 0)
    replacement = lab.start(binary=str(alternate.resolve()) if alternate else None)
    lab.ready()
    lab.input(session, 3, "printf 'AFTER-UPGRADE\\n'\n")
    lab.until_text(session, 'AFTER-UPGRADE\r\n')
    replacement.terminate()
    replacement.wait()
    lab.start()  # Roll back to the original executable.
    lab.ready()
    recovered = lab.call({'History':{'session':session['id']}})['session']
    assert recovered == session
    lab.input(session, 4, "printf 'AFTER-ROLLBACK\\n'\n")
    lab.until_text(session, 'AFTER-ROLLBACK\r\n')
    # Exceed the replay window; the caller observes an explicit gap.
    lab.input(session, 5, "head -c 1200000 /dev/zero | tr '\\000' z; printf 'WINDOW-END\\n'\n")
    wait_for(lambda: lab.read(session)['gap'])
    tail_cursor = 0
    deadline = time.monotonic()+15
    found = False
    while time.monotonic() < deadline:
        output = lab.read(session, tail_cursor)
        tail_cursor = output['next']
        if b'WINDOW-END\r\n' in bytes(output['bytes']):
            found = True
            break
    assert found
    # Natural exit persists the complete bounded window and final tail, releases image.
    lab.input(session, 6, "printf 'FINAL-TAIL\\n'; exit\n")
    final_path = lab.root/'sessions'/session['id']/'final.json'
    wait_for(final_path.exists)
    final = json.loads(final_path.read_text())
    assert len(final['bytes']) <= 1024*1024 and len(final['bytes']) > 16384
    assert b'FINAL-TAIL\r\n' in bytes(final['bytes'])
    wait_for(lambda: not Path('/proc') .joinpath(str(session['host_pid'])).exists())
    assert lab.read(session, final['next']-128)['exited']
    assert lab.call({'Receipt':lab.target(session, request='2')})['state']=='delivered'
    assert command not in (lab.root/'sessions'/session['id']/'receipts'/'2').read_text()
    # Small retained session keeps repeated validation independent of the large replay window.
    lookup = lab.create("scope-check")
    lab.input(lookup, 1, "printf 'TAIL\\n'; exit\n")
    wait_for(lambda: (lab.root / "sessions" / lookup["id"] / "final.json").exists())
    wait_for(lambda: not Path("/proc", str(lookup["host_pid"])).exists())
    check_session_lookup(lab, lookup)
    # Explicit incompatible host endpoint never kills the existing process.
    incompatible = lab.create('incompatible')
    record = lab.root/'sessions'/incompatible['id']/'session.json'
    saved = record.read_text()
    changed = json.loads(saved)
    changed['endpoint']['version'] = 999
    record.write_text(json.dumps(changed))
    assert not wire(lab.endpoint(), {'Read':lab.target(incompatible, cursor=0)})['ok']
    os.kill(incompatible['host_pid'], 0)
    os.kill(incompatible['shell_pid'], 0)
    record.write_text(saved)
    # Real kernel PTY backpressure: raw mode, echo off, child deliberately never reads.
    blocked=lab.create('backpressure',args=['-c','stty raw -echo; echo ok > ready; sleep 7'])
    wait_for(lambda:(lab.root/'ready').exists())
    started=time.monotonic()
    response=wire(lab.endpoint(),{'Input':lab.target(blocked,request='1',bytes=[65]*16384)})
    assert response['ok'] and response['value']['state'] in ('unknown','delivered')
    assert time.monotonic()-started<1
    time.sleep(.25)
    assert lab.read(blocked)['exited'] is False
    receipt=lab.call({'Receipt':lab.target(blocked,request='1')})
    if receipt['state']=='unknown':
        assert lab.call({'Input':lab.target(blocked,request='1',bytes=[65]*16384)})['state']=='unknown'
        assert not wire(lab.endpoint(),{'Input':lab.target(blocked,request='2',bytes=[66])})['ok']
    lab.call({'End':lab.target(blocked)})
    wait_for(lambda:not Path('/proc',str(blocked['host_pid'])).exists(),timeout=4)
    capacity = lab.create('receipt-capacity')
    for sequence in range(1, 1030):
        lab.input(capacity, sequence, '')
        if sequence in (1023,1024,1025,1029):
            assert len(list((lab.root/'sessions'/capacity['id']/'receipts').iterdir())) == min(sequence,1024)
    receipt_dir = lab.root/'sessions'/capacity['id']/'receipts'
    assert len(list(receipt_dir.iterdir())) <= 1024
    assert not wire(lab.endpoint(), {'Input':lab.target(capacity, request='1', bytes=[])})['ok']
    assert lab.input(capacity, 1030, "printf 'CAPACITY-OK\\n'\n")['state'] == 'delivered'
    lab.until_text(capacity,'CAPACITY-OK\r\n')
    print(json.dumps({'backpressure_control':True,'receipt_window':True,'real_pty':True,'single_owner':True,'credential_rejection':True,'persistent_pid':True,'input_once':True,'bounded_replay':True,'final_tail':True,'cross_build':bool(alternate)}))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('node', type=Path)
    parser.add_argument('host', type=Path)
    parser.add_argument('root', type=Path)
    parser.add_argument('--alternate-node', type=Path)
    args = parser.parse_args()
    lab = Lab(args.root, args.node, args.host)
    try:
        verify(lab, args.alternate_node)
    finally:
        lab.cleanup()


if __name__ == '__main__':
    main()
