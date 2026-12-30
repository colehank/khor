#!/usr/bin/env python3
"""Owned TaskRef -> original PTY QA. Roles exchange JSON lines, never SSH or global input."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import select
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'routing'))
from terminal import Lab, act, receive, wait_for
from egress import run

MARKER = 'KHOR_TASK_GUI_SYNTHETIC'
LINE = "printf '%sX' $$ >> desktop-proof"


def emit(event, **fields):
    print(json.dumps(dict(event=event, **fields)), flush=True)


def recv(expected):
    if not select.select([sys.stdin], [], [], 30)[0]:
        raise TimeoutError('owned fixture coordination timed out')
    value = json.loads(sys.stdin.readline())
    if value.get('event') != expected:
        raise RuntimeError('unexpected fixture coordination event')
    return value


def stop_children(children):
    for child in children:
        if child.poll() is None:
            child.terminate()
    for child in children:
        child.wait(timeout=10)


def provider(args):
    root, bins = args.root, args.bins
    peer, tasks = bins / 'khor-peer', bins / 'khor-task'
    lab = Lab(root / 'runtime', bins / 'khor-node', bins / 'khor-session-host')
    children = []
    network = ['--network', str(args.network)] if args.network else []
    bind = 'relay' if args.network else '127.0.0.1:0'
    try:
        identity = recv('identity')['actor']
        lab.start(); lab.ready()
        owner, creator = root / 'owner', root / 'creator'
        node, actor = (run(peer, 'init', p)['id'] for p in (owner, creator))
        assert len({node, actor, identity}) == 3
        for path, other in ((creator, node), (owner, actor), (owner, identity)):
            run(peer, 'pair', path, other)
        run(tasks, 'init', owner)
        with (root / 'owner.stderr').open('w') as log:
            service = subprocess.Popen([str(tasks), *network, 'serve', str(owner), bind, str(lab.root)],
                                       stdout=subprocess.PIPE, stderr=log, text=True)
        children.append(service)
        assert select.select([service.stdout], [], [], 25)[0], 'owned owner startup timed out'
        ready = json.loads(service.stdout.readline())
        assert ready['id'] == node
        if args.network:
            assert ready['addresses'] == []
            address = 'relay'
        else:
            address, = ready['addresses']
            assert address.startswith('127.0.0.1:')
        serial = 0

        def rpc(action, reader=creator, admin=False):
            nonlocal serial
            serial += 1
            path = root / f'action-{serial}.json'
            path.write_text(json.dumps(action)); path.chmod(0o600)
            command = ('admin', owner) if admin else ('call', reader, bind, node, address)
            reply = run(tasks, *network, *command, path)
            assert reply['state'] == 'confirmed', 'owned task action refused'
            return reply['value']

        store = rpc({'op': 'info'})['identity']['generation']
        task = rpc({'op': 'submit', 'store': store, 'request': 'gui-task-context', 'definition': {
            'goal': 'synthetic original-terminal GUI check', 'criteria': ['one input'],
            'execution': {'node': node, 'capability': 'terminal'}}})['progress']['task']
        shell = lab.create('original-gui-shell', args=['-i'])
        session = shell['id']
        record = lab.root / 'sessions' / session / 'session.json'
        original = record.read_bytes()
        for subject, mode in ((actor, 'write'), (identity, 'read')):
            run(peer, 'grant-terminal', owner, lab.root, subject, session, mode)
        binding = {'task': task, 'revision': 1, 'node': node, 'session': session, 'generation': shell['generation']}
        assert rpc({'op': 'bind_session', 'binding': binding}) == binding
        rpc({'op': 'progress_access', 'task': task, 'allowed': True}, admin=True)
        context = rpc({'op': 'context', 'task': task})
        assert context['progress']['latest_run'] is None
        with (root / 'original.stderr').open('w') as log:
            original_client = subprocess.Popen([str(tasks), *network, 'terminal', str(creator), bind,
                node, address, json.dumps(task), 'original', 'write'], stdin=subprocess.PIPE,
                stdout=subprocess.PIPE, stderr=log, text=True)
        children.append(original_client)
        attached = receive(original_client)
        assert attached['ok'] and attached['value']['session']['shell_pid'] == shell['shell_pid']
        first = f"printf '{MARKER}\\n'; printf '%s' $$ > original-pid\n".encode()
        assert act(original_client, {'op': 'input', 'request': '1', 'bytes': list(first)})['ok']
        wait_for(lambda: (lab.root / 'original-pid').read_text() == str(shell['shell_pid']))
        wait_for(lambda: lab.receipt_delivered(shell, 1))
        emit('ready', node=node, hint=address, task=task, binding=binding)
        recv('observed')
        assert not (lab.root / 'desktop-proof').exists()
        assert lab.call({'WriteOffer': lab.target(shell)})['offer']['sequence'] == 2
        run(peer, 'revoke-terminal', owner, actor, session)
        run(peer, 'revoke-terminal', owner, identity, session)
        run(peer, 'grant-terminal', owner, lab.root, identity, session, 'write')
        emit('transferred')
        recv('delivered')
        want = str(shell['shell_pid']) + 'X'
        wait_for(lambda: (lab.root / 'desktop-proof').read_text() == want)
        receipt = wait_for(lambda: lab.receipt_delivered(shell, 2))
        assert receipt['generation'] == shell['generation']
        assert receipt['digest'] == hashlib.sha256((LINE + '\r').encode()).hexdigest()
        assert record.read_bytes() == original
        assert sorted(p.name for p in (lab.root / 'sessions').iterdir()) == [session]
        emit('receipt_verified')
        recv('revoke')
        run(peer, 'revoke-terminal', owner, identity, session)
        emit('revoked')
        recv('cleared')
        assert (lab.root / 'desktop-proof').read_text() == want
        assert lab.receipt_delivered(shell, 2) == receipt
        assert record.read_bytes() == original
        assert sorted(p.name for p in (lab.root / 'sessions').iterdir()) == [session]
        (root / 'result.json').write_text(json.dumps({'passed': True, 'no_run_id': True,
            'original_host_pid': shell['host_pid'], 'original_shell_pid': shell['shell_pid'],
            'one_gui_input_original_receipt': True, 'no_other_session': True}))
        emit('verified')
        recv('client_closed')
    finally:
        try:
            stop_children(children)
        finally:
            lab.cleanup()
    emit('provider_closed')


class Window:
    def __init__(self, args, identity, node, hint):
        self.root, self.bins = args.root, args.bins
        self.report = self.root / 'report.json'
        self.commands = self.root / 'commands.json'
        self.serial = 0
        self.pid = None
        package = self.root / 'KhorTaskContextQA.app'
        executable = package / 'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True)
        executable.symlink_to(self.bins / 'khor-desktop')
        (package / 'Contents/Info.plist').write_bytes(plistlib.dumps({
            'CFBundleExecutable': 'khor-desktop', 'CFBundleIdentifier': 'org.khor.rebuild.task.context.qa',
            'CFBundleName': 'Khor Task Context QA', 'CFBundlePackageType': 'APPL',
            'NSHighResolutionCapable': True, 'NSPrincipalClass': 'NSApplication'}))
        home, local = self.root / 'home', self.root / 'local-runtime'
        home.mkdir(); local.mkdir()
        self.start = time.monotonic()
        self.last = None
        cli = ['--node-data', local, '--receipt-identity', identity, '--receipt-node', node,
               '--receipt-bind', 'relay' if args.network else '127.0.0.1:0', '--receipt-hint', hint,
               '--acceptance-commands', self.commands, '--acceptance-report', self.report,
               '--window-size', '860x700', '--appearance', 'light']
        if args.network:
            cli += ['--receipt-network', args.network]
        subprocess.run(['open', '-n', '-o', str(self.root / 'window.stdout'), '--stderr',
            str(self.root / 'window.stderr'), '--env', f'HOME={home}', str(package), '--args',
            *map(str, cli)], check=True, timeout=20)

    def read(self):
        try:
            value = json.loads(self.report.read_text())
        except (OSError, ValueError):
            return {}
        self.pid = value.get('pid', self.pid)
        state = value.get('receipt')
        if state != self.last:
            self.last = state
            with (self.root / 'states.jsonl').open('a') as log:
                log.write(json.dumps({'elapsed_ms': round((time.monotonic() - self.start) * 1000), 'receipt': state}) + '\n')
        return value

    def wait(self, predicate, seconds=20, before=None):
        end = time.monotonic() + seconds if before is None else before
        while time.monotonic() < end:
            value = self.read()
            if time.monotonic() >= end:
                break
            if predicate(value):
                return value
            time.sleep(min(.05, max(0, end - time.monotonic())))
        raise TimeoutError('owned task GUI state did not converge')

    @staticmethod
    def receipt_ready(value):
        ready = value.get('receipt_readiness')
        return isinstance(ready, dict) and all(ready.get(key) is True for key in
            ('results_enabled', 'active', 'visible', 'ready'))

    def state(self, predicate, before=None):
        def observed(value):
            if getattr(self, '_receipt_started', False) and not self.receipt_ready(value):
                raise RuntimeError('owned task GUI focus or readiness lost')
            return isinstance(value.get('receipt'), dict) and predicate(value['receipt'])
        return self.wait(observed, before=before)

    def _write(self, fields, before):
        if time.monotonic() >= before:
            raise TimeoutError('owned task GUI command deadline')
        self.serial += 1
        temp = self.commands.with_suffix('.new')
        temp.write_text(json.dumps(dict(serial=self.serial, **fields))); temp.chmod(0o600)
        temp.replace(self.commands)
        return self.wait(lambda value: value.get('command_serial') == self.serial, before=before)

    def send(self, before=None, **fields):
        end = time.monotonic() + 20 if before is None else before
        if 'receipt' in fields:
            value = self.wait(lambda value: isinstance(value.get('receipt_readiness'), dict), before=end)
            ready = value['receipt_readiness']
            if ready.get('results_enabled') is not True:
                raise RuntimeError('owned task GUI results unavailable')
            if not self.receipt_ready(value):
                if getattr(self, '_receipt_started', False) or getattr(self, '_receipt_prepared', False):
                    raise RuntimeError('owned task GUI focus lost')
                self._receipt_prepared = True
                self._write(dict(prepare_receipt=True), end)
                self.wait(self.receipt_ready, before=end)
            self._receipt_started = True
        value = self._write(fields, end)
        if 'receipt' in fields:
            ack = value.get('receipt_command')
            if not isinstance(ack, dict) or ack.get('serial') != self.serial or ack.get('guard_passed') is not True:
                raise RuntimeError('owned task GUI command guard rejected')
        return value

    def capture(self, name):
        image = self.root / (name + '.png')
        self.send(capture_image=str(image))
        self.wait(lambda value: value.get('image_ready') and value.get('glyph_pixels', 0) > 0 and image.is_file())
        subprocess.run([str(self.bins / 'khor-desktop'), '--verify-image', str(image)], check=True,
                       stdout=subprocess.DEVNULL, timeout=15)

    def close(self):
        self.read()
        if self.pid is None:
            raise RuntimeError('missing owned GUI PID; manual fixture cleanup required')
        end = time.monotonic() + 10
        signalled = False
        while time.monotonic() < end:
            ps = subprocess.run(['ps', '-ww', '-p', str(self.pid), '-o', 'stat=', '-o', 'command='],
                                capture_output=True, text=True, timeout=3)
            if ps.returncode == 1 and not ps.stdout.strip():
                return
            ps.check_returncode()
            fields = ps.stdout.strip().split(None, 1)
            if fields and fields[0].startswith('Z'):
                return
            if (len(fields) != 2 or str(self.report) not in fields[1]
                    or '--acceptance-report' not in fields[1] or 'khor-desktop' not in fields[1]):
                if len(fields) == 2 and not (fields[1].startswith('(') and fields[1].endswith(')')):
                    raise RuntimeError('refusing to signal unrelated process')
                # Incomplete exit observation: no signal; only positive disappearance succeeds.
                time.sleep(.02)
                continue
            if not signalled:
                try:
                    os.kill(self.pid, signal.SIGTERM)
                except ProcessLookupError:
                    return
                signalled = True
            time.sleep(.05)
        raise TimeoutError('owned GUI cleanup timed out')


def client(args):
    assert platform.system() == 'Darwin', 'client requires a logged-in macOS GUI'
    identity = args.root / 'desktop'
    actor = run(args.bins / 'khor-peer', 'init', identity)['id']
    emit('identity', actor=actor)
    ready = recv('ready')
    assert ready['node'] != actor
    assert set(ready['task']) == {'node', 'store', 'task'}
    assert ready['binding']['task'] == ready['task']
    assert (ready['hint'] == 'relay') == bool(args.network)
    run(args.bins / 'khor-peer', 'pair', identity, ready['node'])
    window = Window.__new__(Window)
    try:
        window.__init__(args, identity, ready['node'], ready['hint'])
        lookup_deadline = time.monotonic() + 20
        window.send(before=lookup_deadline, receipt={'action': 'lookup', 'locator': json.dumps(ready['task'])})
        window.state(lambda s: s['supports_context'] and s['has_current'] and s['sessions'] == 1
                     and not s['phase'] and not s['plan'] and not s['can_request_input'], before=lookup_deadline)
        window.send(receipt={'action': 'observe'})
        window.state(lambda s: s['terminal_ready'] and s['terminal_fixture_visible'] and not s['terminal_controller'])
        window.send(receipt={'action': 'terminal_control'})
        window.send(receipt={'action': 'terminal_send', 'text': LINE})
        window.state(lambda s: s['terminal_ready'] and not s['terminal_controller'] and not s['terminal_input_present'])
        window.capture('observing')
        emit('observed'); recv('transferred')
        window.state(lambda s: s['can_request_input'])
        window.send(receipt={'action': 'terminal_stop'})
        window.send(receipt={'action': 'observe'})
        window.state(lambda s: s['terminal_ready'] and s['terminal_fixture_visible'] and not s['terminal_controller'])
        window.send(receipt={'action': 'terminal_control'})
        window.state(lambda s: s['terminal_controller'] and s['terminal_can_send'] and s['terminal_input_present'])
        window.send(receipt={'action': 'terminal_send', 'text': LINE})
        window.state(lambda s: s['terminal_delivered'] and s['terminal_can_send'])
        window.capture('delivered')
        emit('delivered'); recv('receipt_verified')
        emit('revoke'); recv('revoked')
        window.state(lambda s: s['sessions'] == 0 and not s['terminal_ready'] and not s['terminal_controller']
                     and not s['terminal_fixture_visible'] and not s['terminal_input_present'])
        window.send(receipt={'action': 'terminal_control'})
        window.send(receipt={'action': 'terminal_send', 'text': LINE})
        window.state(lambda s: s['sessions'] == 0 and not s['terminal_ready'] and not s['terminal_input_present'])
        window.capture('revoked')
        local_sessions = args.root / 'local-runtime' / 'sessions'
        assert not local_sessions.exists() or not list(local_sessions.iterdir())
        emit('cleared'); recv('verified')
        (args.root / 'result.json').write_text(json.dumps({'passed': True, 'real_gpui': True,
            'task_ref_without_run': True, 'explicit_control': True, 'revocation_cleared': True,
            'no_local_session': True}))
    finally:
        if hasattr(window, 'report'):
            window.close()
    emit('client_closed'); recv('provider_closed')


def local(args):
    children = []
    try:
        def launch(role):
            command = [sys.executable, '-B', str(Path(__file__).resolve()), role,
                       '--bins', str(args.bins), '--root', str(args.root / role)]
            if args.network:
                command += ['--network', str(args.network)]
            with (args.root / (role + '.stderr')).open('w') as log:
                process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                           stderr=log, text=True)
            children.append(process)
            return process
        owner, viewer = launch('provider'), launch('client')
        for sender, receiver, expected in [
            (viewer, owner, 'identity'), (owner, viewer, 'ready'),
            (viewer, owner, 'observed'), (owner, viewer, 'transferred'),
            (viewer, owner, 'delivered'), (owner, viewer, 'receipt_verified'),
            (viewer, owner, 'revoke'), (owner, viewer, 'revoked'),
            (viewer, owner, 'cleared'), (owner, viewer, 'verified'),
            (viewer, owner, 'client_closed'), (owner, viewer, 'provider_closed'),
        ]:
            assert select.select([sender.stdout], [], [], 30)[0], 'owned role timed out'
            message = json.loads(sender.stdout.readline())
            assert message.get('event') == expected, 'owned role event mismatch'
            receiver.stdin.write(json.dumps(message) + '\n'); receiver.stdin.flush()
            emit(expected)
        assert all(process.wait(timeout=10) == 0 for process in children)
        (args.root / 'result.json').write_text(json.dumps({'passed': True, 'roles': 2}))
    finally:
        stop_children(children)


def interrupted(*_):
    raise SystemExit('owned fixture interrupted')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('role', choices=('provider', 'client', 'local'))
    parser.add_argument('--bins', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True, help='new private evidence directory')
    parser.add_argument('--network', type=Path, help='explicit isolated relay policy; otherwise loopback')
    args = parser.parse_args()
    if not __debug__:
        parser.error('run without Python -O')
    os.umask(0o077)
    signal.signal(signal.SIGTERM, interrupted)
    args.bins = args.bins.resolve(strict=True)
    args.root = args.root.resolve()
    args.root.mkdir(mode=0o700)
    if args.network:
        args.network = args.network.resolve(strict=True)
    {'provider': provider, 'client': client, 'local': local}[args.role](args)


if __name__ == '__main__':
    main()
