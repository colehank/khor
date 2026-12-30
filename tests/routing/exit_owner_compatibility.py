#!/usr/bin/env python3
"""Normal actual-CLI exit-owner upgrade/rollback, using private synthetic stores."""
import argparse
import hashlib
import http.server
import json
import os
from pathlib import Path
import selectors
import signal
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
BODY = b'ordinary-exit-compatibility'
OLD_SOURCE = '4f58c33be'
NEW_SOURCE = 'f5171dc9a'


class CheckError(RuntimeError):
    pass


def require(value, label):
    if not value:
        raise CheckError(label)


def private_json(path, value):
    data = (json.dumps(value, indent=2) + '\n').encode()
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), 'wb') as output:
        output.write(data)


def digest(path):
    result = hashlib.sha256()
    with path.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            result.update(block)
    return result.hexdigest()


def preflight(old_bins, new_bins, root):
    # Check before creating any fixture state or launching any executable.
    if root.exists():
        raise FileExistsError('evidence root must be new')
    old, new = old_bins / 'khor-route', new_bins / 'khor-route'
    require(old.is_file() and new.is_file(), 'missing_route_binary')
    hashes = {'old': digest(old), 'new': digest(new)}
    require(hashes['old'] != hashes['new'], 'distinct_route_builds_required')
    return old, new, hashes


def ready_address(value, expected_id):
    # Known callers consume these fields; new management metadata is additive.
    require(value.get('id') == expected_id, 'owner_identity_changed')
    addresses = value.get('addresses')
    require(isinstance(addresses, list) and bool(addresses), 'owner_address_unconfirmed')
    require(isinstance(addresses[0], str), 'owner_address_unconfirmed')
    return addresses[0]


class Lab:
    def __init__(self, root, temporary_parent):
        self.root = root
        root.mkdir(mode=0o700)
        for name in ('home', 'config'):
            (root / name).mkdir(mode=0o700)
        self.temporary = Path(tempfile.mkdtemp(prefix='xc57-', dir=temporary_parent))
        self.temporary.chmod(0o700)
        self.env = {key: os.environ[key] for key in ('PATH', 'LANG', 'LC_ALL', 'TZ') if key in os.environ}
        self.env.update(HOME=str(root / 'home'), XDG_CONFIG_HOME=str(root / 'config'),
                        TMPDIR=str(self.temporary))
        self.children = []
        self.serial = 0
        self.stages = []
        self.forced_cleanup = False

    def command(self, binary, *arguments, ok=True):
        self.serial += 1
        reply = subprocess.run([str(binary), *map(str, arguments)], env=self.env, cwd=self.root,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=20)
        for name, data in (('stdout', reply.stdout), ('stderr', reply.stderr)):
            path = self.root / ('command-%03d.%s' % (self.serial, name))
            with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'wb') as output:
                output.write(data)
        require((reply.returncode == 0) == ok, 'unexpected_cli_return')
        return json.loads(reply.stdout) if ok else reply

    def start(self, binary, store, identity, bind='127.0.0.1:0'):
        path = self.root / ('owner-%d.stderr' % len(self.children))
        with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'wb') as log:
            process = subprocess.Popen([str(binary), 'serve', str(store), bind], env=self.env,
                                       cwd=self.root, stdin=subprocess.DEVNULL,
                                       stdout=subprocess.PIPE, stderr=log, start_new_session=True)
        self.children.append(process)
        deadline, data = time.monotonic() + 20, b''
        with selectors.DefaultSelector() as poll:
            poll.register(process.stdout, selectors.EVENT_READ)
            while b'\n' not in data:
                left = deadline - time.monotonic()
                require(left > 0 and poll.select(left), 'owner_startup_unconfirmed')
                part = os.read(process.stdout.fileno(), 4096 - len(data))
                require(part and len(data) + len(part) < 4096, 'owner_ready_unconfirmed')
                data += part
        value = json.loads(data.split(b'\n', 1)[0])
        private_json(self.root / ('owner-%d.ready.json' % (len(self.children) - 1)), value)
        address = ready_address(value, identity)
        return process, address, value

    def stop(self, process):
        require(process.poll() is None, 'owner_exited_before_normal_close')
        process.send_signal(signal.SIGINT)
        require(process.wait(timeout=10) == 0, 'owner_normal_close_failed')

    def stage(self, name):
        self.stages.append({'stage': name, 'passed': True})
        private_json(self.root / 'stages.json', self.stages)

    def cleanup(self):
        for process in self.children:
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
        for process in self.children:
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.forced_cleanup = True
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
            if process.stdout:
                process.stdout.close()
        # Remove only our empty temporary base, never recursively erase evidence.
        self.temporary.rmdir()
        require(not self.forced_cleanup, 'owned_cleanup_was_forced')


def verify(old, new, hashes, root, temporary_parent):
    lab = Lab(root, temporary_parent)
    private_json(root / 'inputs.json', {'old_binary': str(old), 'new_binary': str(new),
                 'expected_sources': {'old': OLD_SOURCE, 'new': NEW_SOURCE},
                 'binary_sha256': hashes, 'child_home': lab.env['HOME'],
                 'child_tmpdir': lab.env['TMPDIR']})
    counts = []

    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            require(self.path == '/normal', 'unexpected_synthetic_request')
            counts.append(1)
            self.send_response(200)
            self.send_header('Content-Length', str(len(BODY)))
            self.end_headers()
            self.wfile.write(BODY)

        def log_message(self, *_):
            pass

    target, worker = None, None
    result = {'passed': False, 'scope': 'normal loopback Route CLI owner compatibility',
              'expected_sources': {'old': OLD_SOURCE, 'new': NEW_SOURCE},
              'binary_sha256': hashes, 'source_provenance': 'requires coordinator build records'}
    try:
        target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
        worker = threading.Thread(target=target.serve_forever)
        worker.start()
        result['phase'] = 'old_owner'
        a, b, c = [root / name for name in ('a', 'b', 'c')]
        aid, bid, cid = [lab.command(old, 'init', p)['id'] for p in (a, b, c)]
        for store, peer in ((a, bid), (b, aid), (b, cid), (c, bid)):
            lab.command(old, 'pair', store, peer)
        destination = '127.0.0.1:%d' % target.server_port
        published = lab.command(old, 'publish-exit', c, 'normal-exit', destination)
        cp, caddr, old_ready = lab.start(old, c, cid)
        route = lab.command(old, 'publish-route', b, 'normal-route', cid, caddr,
                            published['resource'], published['generation'], destination)
        bp, baddr, _ = lab.start(old, b, bid)
        lab.command(old, 'grant-route', b, route['resource'], aid, 60000)

        def grant(binary, ttl, ok=True):
            value = lab.command(binary, 'grant-exit', c, published['resource'], bid, aid, ttl, ok=ok)
            if ok:
                require(value == {'granted': True}, 'grant_stdout_changed')
            return value

        serial = 0

        def fetch(binary, complete=True):
            nonlocal serial
            serial += 1
            request = root / ('request-%d.json' % serial)
            private_json(request, {'route': route, 'request': serial, 'path': '/normal'})
            before = len(counts)
            reply = lab.command(binary, 'fetch', a, '127.0.0.1:0', bid, baddr, request)
            if complete:
                require(reply['state'] == 'complete' and bytes(reply['response']['bytes']) == BODY,
                        'normal_fetch_incomplete')
                require(len(counts) == before + 1, 'normal_fetch_not_once')
            else:
                require(reply['state'] == 'unknown' and reply['response'] is None,
                        'withdrawal_outcome_changed')
                require(len(counts) == before, 'withdrawn_fetch_reached_target')

        grant(old, 60000)
        fetch(old)
        fetch(new)
        lab.stage('old_owner_old_manager_and_both_wire_clients')
        before = (c / 'routing-policy.json').read_bytes()
        declined = grant(new, 60000, ok=False)
        require(not declined.stdout.strip() and b'upgrade or restart' in declined.stderr,
                'old_owner_upgrade_guidance_missing')
        require((c / 'routing-policy.json').read_bytes() == before, 'declined_grant_changed_policy')
        fetch(new)
        lab.stage('new_manager_old_owner_explicit_upgrade_guidance')
        withdrew = grant(new, 0, ok=False)
        require(not withdrew.stdout.strip() and b'active flows unconfirmed' in withdrew.stderr
                and b'upgrade or restart' in withdrew.stderr, 'withdrawal_confirmation_misreported')
        fetch(new, complete=False)
        grant(old, 60000)
        fetch(old)
        lab.stage('old_owner_persistent_withdrawal_is_not_confirmed_retirement')

        lab.stop(bp)
        lab.stop(cp)
        result['phase'] = 'new_owner'
        cp, address, new_ready = lab.start(new, c, cid, caddr)
        require(address == caddr and new_ready.get('exit_administration') in ('bound', 'serving'),
                'new_owner_management_unavailable')
        bp, address, _ = lab.start(new, b, bid, baddr)
        require(address == baddr, 'executor_address_changed')
        require(lab.command(new, 'routes', a, '127.0.0.1:0', bid, baddr) == [],
                'restart_reused_old_route_grant')
        lab.command(new, 'grant-route', b, route['resource'], aid, 60000)
        grant(old, 60000)
        fetch(old)
        lab.stage('new_owner_old_manager_legacy_persistence_and_old_client')
        grant(new, 0)
        fetch(old, complete=False)
        grant(new, 60000)
        fetch(new)
        lab.stage('new_owner_new_manager_normal_confirmed_grant_and_withdrawal')
        grant(old, 0)
        fetch(new, complete=False)
        lab.stage('new_owner_old_manager_legacy_withdrawal')

        lab.stop(bp)
        lab.stop(cp)
        require(not (b / 'exit-owner.json').exists() and not (c / 'exit-owner.json').exists(),
                'normal_owner_publication_not_cleaned')
        result['phase'] = 'restored_old_owner'
        cp, address, restored_ready = lab.start(old, c, cid, caddr)
        require(address == caddr and set(restored_ready) == set(old_ready), 'old_ready_shape_changed')
        bp, address, _ = lab.start(old, b, bid, baddr)
        require(address == baddr, 'restored_executor_address_changed')
        lab.command(old, 'grant-route', b, route['resource'], aid, 60000)
        grant(old, 60000)
        fetch(new)
        lab.stop(bp)
        lab.stop(cp)
        lab.stage('normal_close_and_old_owner_reopening_of_same_store')
        require(len(counts) == 7, 'synthetic_get_count_changed')
        result.update(passed=True, stages=lab.stages, target_gets=len(counts),
                      old_manager_semantics='legacy_persistence_only',
                      new_manager_old_owner='explicit_upgrade_or_unconfirmed',
                      known_ready_fields_preserved=True)
    except Exception as error:
        result.update(failure=str(error) if isinstance(error, CheckError) else type(error).__name__,
                      stages=lab.stages, target_gets=len(counts), failed_command=lab.serial)
    finally:
        try:
            lab.cleanup()
            result['owned_processes_reaped'] = True
            result['owned_temporary_base_removed'] = True
        except Exception as error:
            result.update(passed=False, cleanup_failure=type(error).__name__)
        if target is not None:
            if worker is not None and worker.is_alive():
                target.shutdown()
            target.server_close()
        if worker is not None:
            worker.join(timeout=5)
            if worker.is_alive():
                result.update(passed=False, cleanup_failure='target_worker_not_joined')
        private_json(root / 'result.json', result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--old-bins', type=Path, required=True)
    parser.add_argument('--new-bins', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--temporary-parent', type=Path)
    args = parser.parse_args()
    require(__debug__, 'assertions_required')
    root = args.root.absolute()
    old, new, hashes = preflight(args.old_bins.resolve(), args.new_bins.resolve(), root)
    parent = args.temporary_parent or Path(os.environ.get('TMPDIR') or tempfile.gettempdir())
    require(parent.is_absolute() and parent.is_dir(), 'temporary_parent_unavailable')
    result = verify(old, new, hashes, root, parent)
    print(json.dumps(result, separators=(',', ':')))
    return 0 if result['passed'] else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Exception as error:
        print(json.dumps({'passed': False, 'preparation_error':
                          str(error) if isinstance(error, CheckError) else type(error).__name__}), file=sys.stderr)
        sys.exit(1)
