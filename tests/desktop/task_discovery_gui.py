#!/usr/bin/env python3
"""Real GPUI plus synthetic device processes; no physical-device claim."""
import argparse
import http.server
import json
import os
from pathlib import Path
import platform
import select
import signal
import subprocess
import sys
import threading
import time

sys.dont_write_bytecode = True
from task_context_gui import Window, emit, recv, stop_children, interrupted, run

BODY = b'KHOR_DISCOVERY_SYNTHETIC_RESULT'
EVENTS = [
    ('client', 'provider', 'identity'), ('provider', 'client', 'ready'),
    ('client', 'provider', 'denied'), ('provider', 'client', 'shared'),
    ('client', 'provider', 'body_denied'), ('provider', 'client', 'granted'),
    ('client', 'provider', 'preview_live'), ('provider', 'client', 'body_revoked'),
    ('client', 'provider', 'progress_revoke'), ('provider', 'client', 'progress_revoked'),
    ('client', 'provider', 'hidden'), ('provider', 'client', 'restored'),
    ('client', 'provider', 'grant_not_revived'), ('provider', 'client', 'creator_repaired'),
    ('client', 'provider', 'cleared'), ('provider', 'client', 'verified'),
    ('client', 'provider', 'client_closed'), ('provider', 'client', 'provider_closed'),
]


def wait(predicate, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = predicate()
        if value:
            return value
        time.sleep(.05)
    raise TimeoutError('synthetic discovery fixture did not converge')


def provider(args):
    peer, route, tasks = [args.bins / name for name in ('khor-peer', 'khor-route', 'khor-task')]
    children, counts = [], []
    entered, release = threading.Event(), threading.Event()

    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            entered.set()
            if not release.wait(12):
                self.send_error(503)
                return
            self.send_response(200)
            self.send_header('Content-Length', str(len(BODY)))
            self.end_headers()
            self.wfile.write(BODY)

        def log_message(self, *_):
            pass

    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    target.daemon_threads = True
    worker = threading.Thread(target=target.serve_forever, daemon=True)
    worker.start()
    network = ['--network', str(args.network)] if args.network else []
    bind = 'relay' if args.network else '127.0.0.1:0'
    serial = 0

    def serve(binary, data):
        with (args.root / (data.name + '.stderr')).open('w') as log:
            child = subprocess.Popen([str(binary), *network, 'serve', str(data), bind],
                                     stdout=subprocess.PIPE, stderr=log, text=True)
        children.append(child)
        assert select.select([child.stdout], [], [], 25)[0], 'synthetic service startup timed out'
        ready = json.loads(child.stdout.readline())
        if args.network:
            assert ready['addresses'] == []
            return 'relay'
        address, = ready['addresses']
        assert address.startswith('127.0.0.1:')
        return address

    try:
        reader = recv('identity')['actor']
        owner, creator, exit_node = [args.root / name for name in ('o', 'a', 'e')]
        node, actor, exit_id = [run(peer, 'init', data)['id'] for data in (owner, creator, exit_node)]
        assert len({node, actor, exit_id, reader}) == 4
        for data, other in ((creator, node), (owner, actor), (owner, reader),
                            (owner, exit_id), (exit_node, node)):
            run(peer, 'pair', data, other)
        run(tasks, 'init', owner)
        destination = '127.0.0.1:' + str(target.server_port)
        publication = run(route, 'publish-exit', exit_node, 'exit', destination)
        exit_hint = serve(route, exit_node)
        choice = run(route, 'publish-route', owner, 'route', exit_id, exit_hint,
                     'exit', publication['generation'], destination)
        hint = serve(tasks, owner)
        run(route, 'grant-route', owner, 'route', actor, 60000)
        run(route, 'grant-exit', exit_node, 'exit', node, actor, 60000)

        def rpc(action, admin=False):
            nonlocal serial
            serial += 1
            path = args.root / f'a{serial}.json'
            path.write_text(json.dumps(action)); path.chmod(0o600)
            command = ('admin', owner) if admin else ('call', creator, bind, node, hint)
            # Each creator action is an actual independent khor-task process.
            # run waits for successful exit; no creator daemon remains alive.
            reply = run(tasks, *network, *command, path)
            assert reply['state'] == 'confirmed', 'synthetic action refused'
            return reply['value']

        generation = rpc({'op': 'info'})['identity']['generation']
        task = rpc({'op': 'submit', 'store': generation, 'request': 'discovery-original', 'definition': {
            'goal': 'synthetic offline creator result', 'criteria': ['one controlled response'],
            'input': {'bytes': list(json.dumps({'route': choice, 'path': '/controlled'}).encode())},
            'execution': {'node': node, 'capability': 'http-get'}}})['progress']['task']
        accepted = rpc({'op': 'start', 'task': task, 'revision': 1,
                        'request': 'discovery-run', 'operation': 1})
        assert accepted['applied']
        assert entered.wait(12), 'executor never reached controlled target'
        # The last creator process has exited before the original result exists.
        # All following reads/mutations use only the execution node owner.
        release.set()
        run_id = accepted['run']['id']

        def completed():
            value = rpc({'op': 'run', 'task': task, 'run': run_id}, True)
            return value if value['phase'] == 'completed' else None

        original = wait(completed)
        reference = original['artifacts'][0]['reference']
        assert counts == ['/controlled']
        assert all(artifact['reference']['task'] == task and artifact['run'] == run_id
                   for artifact in original['artifacts'])
        emit('ready', node=node, hint=hint, creator_offline=True)
        recv('denied')
        rpc({'op': 'progress_access', 'task': task, 'allowed': True}, True)
        emit('shared'); recv('body_denied')
        rpc({'op': 'body_grant', 'reference': reference, 'device': reader, 'ttl_seconds': 60}, True)
        emit('granted'); recv('preview_live')
        rpc({'op': 'body_access', 'reference': reference, 'allowed': False}, True)
        emit('body_revoked'); recv('progress_revoke')
        rpc({'op': 'progress_access', 'task': task, 'allowed': False}, True)
        emit('progress_revoked'); recv('hidden')
        rpc({'op': 'progress_access', 'task': task, 'allowed': True}, True)
        emit('restored'); recv('grant_not_revived')
        run(peer, 'revoke', owner, actor)
        run(peer, 'pair', owner, actor)
        emit('creator_repaired'); recv('cleared')
        assert rpc({'op': 'run', 'task': task, 'run': run_id}, True) == original
        assert counts == ['/controlled'], 'discovery re-executed original work'
        (args.root / 'result.json').write_text(json.dumps({
            'passed': True, 'synthetic_identities': 4, 'creator_process_exited_before_result': True,
            'original_run_unchanged': True, 'controlled_get_count': 1,
            'physical_devices_verified': False}))
        emit('verified'); recv('client_closed')
    finally:
        release.set()
        try:
            stop_children(children)
        finally:
            target.shutdown(); target.server_close(); worker.join(timeout=5)
    emit('provider_closed')


def validate_ready(ready, actor, relay):
    if set(ready) != {'event', 'node', 'hint', 'creator_offline'}:
        raise ValueError('no task locator handoff permitted')
    if (ready['event'] != 'ready' or ready['node'] == actor or ready['creator_offline'] is not True
            or not isinstance(ready['node'], str) or not isinstance(ready['hint'], str)
            or (ready['hint'] == 'relay') != relay
            or (not relay and not ready['hint'].startswith('127.0.0.1:'))):
        raise ValueError('invalid synthetic execution route or creator lifecycle')


def confirmed_listing(state, count):
    return (state.get('discovery_confirmed') is True and state.get('discovering') is False
            and type(state.get('discovered_tasks')) is int and state['discovered_tasks'] == count)


def denied_preview(state):
    return (state.get('body_denied') is True and state.get('checking') is False
            and state.get('preview') is False and state.get('phase') == 'completed')


def client(args):
    assert platform.system() == 'Darwin', 'requires a logged-in macOS GUI'
    identity = args.root / 'reader'
    actor = run(args.bins / 'khor-peer', 'init', identity)['id']
    emit('identity', actor=actor)
    ready = recv('ready')
    validate_ready(ready, actor, bool(args.network))
    run(args.bins / 'khor-peer', 'pair', identity, ready['node'])
    window = Window.__new__(Window)
    try:
        window.__init__(args, identity, ready['node'], ready['hint'])
        window.send(receipt={'action': 'discover'})
        window.state(lambda s: confirmed_listing(s, 0))
        emit('denied'); recv('shared')

        def open_original():
            window.send(receipt={'action': 'discover'})
            window.state(lambda s: confirmed_listing(s, 1))
            window.send(receipt={'action': 'select_task', 'index': 0})
            window.state(lambda s: s['supports_context'] and s['task_phase'] == 'results_available'
                         and not s['plan'] and not s['terminal_ready'])
            window.send(receipt={'action': 'current_run'})
            window.state(lambda s: s['phase'] == 'completed' and s['artifacts'] == 2)

        open_original()
        window.send(receipt={'action': 'preview', 'index': 0})
        window.state(denied_preview)
        emit('body_denied'); recv('granted')
        window.send(receipt={'action': 'preview', 'index': 0})
        window.state(lambda s: s['preview'] and s['phase'] == 'completed')
        end = time.monotonic() + 6
        while time.monotonic() < end:
            value = window.read().get('receipt', {})
            assert value.get('preview') and value.get('phase') == 'completed', 'live proof lost'
            time.sleep(.1)
        window.capture('granted')
        emit('preview_live'); recv('body_revoked')
        window.state(lambda s: s['body_denied'] and not s['preview'] and s['phase'] == 'completed')
        window.send(receipt={'action': 'preview', 'index': 0})
        window.state(denied_preview)
        emit('progress_revoke'); recv('progress_revoked')
        window.state(lambda s: s['progress_denied'] and not s['preview'] and not s['phase'] and not s['task_phase'])
        window.send(receipt={'action': 'discover'})
        window.state(lambda s: confirmed_listing(s, 0))
        emit('hidden'); recv('restored')
        open_original()
        window.send(receipt={'action': 'preview', 'index': 0})
        window.state(denied_preview)
        emit('grant_not_revived'); recv('creator_repaired')
        window.send(receipt={'action': 'discover'})
        window.state(lambda s: confirmed_listing(s, 0) and s['progress_denied']
                     and not s['phase'] and not s['preview'])
        window.capture('revoked')
        sessions = args.root / 'local-runtime/sessions'
        assert not sessions.exists() or not list(sessions.iterdir())
        emit('cleared'); recv('verified')
        (args.root / 'result.json').write_text(json.dumps({
            'passed': True, 'real_gpui': True, 'no_task_json_or_run_id_handoff': True,
            'original_context_discovered': True, 'independent_body_progress_revocation': True,
            'old_authority_not_revived': True, 'physical_devices_verified': False}))
    finally:
        if hasattr(window, 'report'):
            window.close()
    emit('client_closed'); recv('provider_closed')


def local(args):
    assert platform.system() == 'Darwin', 'local mode requires a logged-in macOS GUI'
    children, roles = [], {}
    try:
        for role in ('provider', 'client'):
            command = [sys.executable, '-B', str(Path(__file__).resolve()), role,
                       '--bins', str(args.bins), '--root', str(args.root / role[0])]
            if args.network:
                command += ['--network', str(args.network)]
            with (args.root / (role + '.stderr')).open('w') as log:
                process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                           stderr=log, text=True)
            roles[role] = process; children.append(process)
        for sender, receiver, expected in EVENTS:
            source, destination = roles[sender], roles[receiver]
            assert select.select([source.stdout], [], [], 30)[0], 'owned role timed out'
            message = json.loads(source.stdout.readline())
            assert message.get('event') == expected, 'owned role event mismatch'
            destination.stdin.write(json.dumps(message) + '\n'); destination.stdin.flush()
            emit(expected)
        assert all(process.wait(timeout=10) == 0 for process in children)
        (args.root / 'result.json').write_text(json.dumps({
            'passed': True, 'real_gpui': True, 'controlled_get_count': 1,
            'creator_offline': True, 'physical_devices_verified': False}))
    finally:
        stop_children(children)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('role', choices=('provider', 'client', 'local'))
    parser.add_argument('--bins', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True, help='new private short evidence path')
    parser.add_argument('--network', type=Path, help='explicit isolated Relay policy; otherwise loopback')
    args = parser.parse_args()
    if not __debug__:
        parser.error('run without Python -O')
    args.bins = args.bins.resolve(strict=True)
    args.root = args.root.resolve()
    if len(os.fsencode(args.root)) > 55:
        parser.error('use an evidence root no longer than 55 bytes for private Unix sockets')
    if args.network:
        args.network = args.network.resolve(strict=True)
    os.umask(0o077)
    signal.signal(signal.SIGTERM, interrupted)
    args.root.mkdir(mode=0o700)
    {'provider': provider, 'client': client, 'local': local}[args.role](args)


if __name__ == '__main__':
    main()
