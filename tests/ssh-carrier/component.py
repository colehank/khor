#!/usr/bin/env python3
"""Real TLS/PTY component; default not_ssh or explicit isolated production SSH.

Never builds, installs, configures services or accesses real user credentials.
"""
import argparse
import json
import os
import pwd
from pathlib import Path
import select
import signal
import stat
import subprocess
import sys
import time

TESTS = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TESTS / 'peer-relay'), str(TESTS / 'recovery')]
from create_receipt import resolve_create
from g5_business_support import Owned, wait
from local_trace import LocalTrace
from runtime_gate import RuntimeGate
from effect import wait_for_effect

DRIVER_TEST = 'peer::ssh_carrier::component::real_fixed_service_pty_component_not_ssh'
SSH_DRIVER_TEST = 'peer::ssh_carrier::component::real_private_openssh_pty_component'
LIMIT = 262144
NOT_SSH = 'fixed_service_stdio_not_ssh'
PRIVATE_SSH = 'private_openssh'
REQUIRED = ('original_pty', 'readonly_input_denied', 'shared_writer_exclusion',
            'cancel_preserved_native_connection', 'revoked_read_denied', 'other_session_preserved')

if not __debug__:
    raise RuntimeError('run acceptance without -O')


def accepted(summary, calls, effect, transport=NOT_SSH):
    """Missing observations are never zero or success."""
    return (isinstance(summary, dict) and summary.get('passed') is True
            and summary.get('transport') == transport
            and transport in (NOT_SSH, PRIVATE_SSH)
            and summary.get('production_ssh_path') is (transport == PRIVATE_SSH)
            and all(summary.get(key) is True for key in REQUIRED)
            and type(summary.get('source_input_calls')) is int and summary['source_input_calls'] == 1
            and calls is not None and sum(kind == 'Input' for kind, _ in calls) == 1
            and type(summary.get('original_receipt_queries')) is int
            and 0 <= summary['original_receipt_queries'] <= 8
            and effect == b'X'
            and all(type(summary.get(key)) in (int, float) and 0 <= summary[key] < 8000
                    for key in ('cancel_release_ms', 'final_release_ms')))


class ComponentOwned(Owned):
    def __init__(self, root, home):
        super().__init__(root)
        self.environment = dict(os.environ, HOME=str(home))
        for key in ('ENV', 'BASH_ENV', 'CDPATH'):
            self.environment.pop(key, None)

    def run(self, *argv, within=15):
        value = subprocess.run(list(map(str, argv)), capture_output=True, timeout=within,
                               env=self.environment)
        if value.returncode: raise RuntimeError('admin_refused')
        if len(value.stdout) > LIMIT: raise RuntimeError('admin_bound')
        return json.loads(value.stdout)

    def launch(self, *argv, env=None, group=False):
        child = subprocess.Popen(list(map(str, argv)), stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 env=env or self.environment, start_new_session=group)
        self.children.append(child)
        self.buffers[child.pid] = b''
        self.traces[child.pid] = LocalTrace(child.stderr)
        return child


class Lines:
    def __init__(self, child):
        self.child = child
        self.pending = b''
        self.raw = bytearray()

    def line(self, until):
        while b'\n' not in self.pending:
            left = until - time.monotonic()
            if left <= 0 or not select.select([self.child.stdout], [], [], left)[0]:
                raise TimeoutError('driver stage deadline')
            block = os.read(self.child.stdout.fileno(), 8192)
            if not block:
                raise EOFError('driver exited before summary')
            if len(self.raw) + len(block) > LIMIT:
                raise ValueError('driver stdout bound')
            self.raw.extend(block)
            self.pending += block
        line, self.pending = self.pending.split(b'\n', 1)
        return line


def error_class(error):
    if isinstance(error, TimeoutError): return 'deadline'
    if isinstance(error, EOFError): return 'owned_process_exited'
    if isinstance(error, OSError): return 'fixture_io_error'
    if isinstance(error, (ValueError, json.JSONDecodeError)): return 'fixture_format_error'
    if isinstance(error, AssertionError): return 'component_condition_failed'
    return 'runtime_fixture_error'


def session_scope(session):
    """Project public Create metadata; never request/read the internal Endpoint."""
    value = {key: session[key] for key in ('id', 'generation')}
    if not all(isinstance(item, str) and item for item in value.values()):
        raise ValueError('public session scope missing')
    return value


def environment(args):
    """Stat only the explicit HOME, never inspect credentials or SSH config."""
    root = args.root.absolute()
    if not args.private_ssh:
        if args.qa_home is not None:
            raise ValueError('qa-home requires explicit private-ssh mode')
        return root, root / 'target-home', NOT_SSH
    if args.qa_home is None:
        raise ValueError('private-ssh requires its explicitly provisioned HOME')
    home = args.qa_home.absolute()
    metadata = home.lstat()
    if (not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid()
            or metadata.st_mode & 0o077 or home.resolve() != home):
        raise ValueError('private-ssh HOME must be a real current-user private directory')
    if Path(pwd.getpwuid(os.getuid()).pw_dir).resolve(strict=True) != home:
        raise ValueError('OpenSSH account home must be the isolated QA HOME')
    if Path(os.environ.get('HOME', '')).absolute() != home:
        raise ValueError('enter the isolated HOME before private-ssh acceptance')
    parent = root.parent.resolve(strict=True)
    if root == home or not (parent == home or home in parent.parents):
        raise ValueError('private-ssh run root must be inside its isolated HOME')
    return root, home, PRIVATE_SSH


def run(args):
    root, home, transport = environment(args)
    # mkdir(exist_ok=False) and 077 prevent touching an earlier run or real HOME.
    root.mkdir(mode=0o700)
    if len(os.fsencode(home / ".khor/rebuild/ssh-carrier/carrier.sock")) >= 104:
        raise ValueError("use a short private fixture root for the Unix socket")
    owned = ComponentOwned(root, home)
    sessions, errors = [], []
    gate = driver = lines = entered = release = None
    runtime = root / 'runtime'
    effect = root / 'effects'
    result = dict(version=1, passed=False, transport=transport,
                  actual_ssh_verified=False, phase='setup', original_input_dispatches=None,
                  once_after_process_stop=None, component=None, errors=errors)
    try:
        runtime.mkdir(mode=0o700)
        if transport == NOT_SSH: home.mkdir(mode=0o700)
        source, target = root / 'source', root / 'target'
        owned.launch(args.node, 'serve', runtime, args.host)
        wait(lambda: (runtime / 'node.json').exists())
        def create(spec):
            def invoke(action, remaining):
                value = subprocess.run([str(args.node), 'request', str(runtime), json.dumps(action)],
                                       capture_output=True, timeout=min(7, remaining), env=owned.environment)
                assert value.stdout and len(value.stdout) <= LIMIT
                return value.returncode, json.loads(value.stdout)
            return resolve_create(invoke, spec, sessions.append)
        alpha = create(dict(request='ssh-component-alpha', cwd=str(root), program='/bin/sh', args=['-i']))
        beta = create(dict(request='ssh-component-beta', cwd=str(root), program='/bin/sh', args=['-i']))
        gate = RuntimeGate(root / 'gateway', runtime, alpha)
        gate.add_session(beta)
        def admin(*argv): return owned.run(args.peer, *argv)
        aid, bid = [admin('init', data)['id'] for data in (source, target)]
        admin('pair', source, bid); admin('pair', target, aid)
        admin('grant-terminal', target, gate.root, aid, alpha['id'], 'write')
        admin('grant-terminal', target, gate.root, aid, beta['id'], 'read')
        private_env = dict(owned.environment)
        server = owned.launch(args.peer, '--allow-ssh-carrier', 'serve-terminal', target,
                              '127.0.0.1:0', gate.root, env=private_env)
        ready = owned.receive(server)
        assert ready['id'] == bid and len(ready['addresses']) == 1
        plan = root / 'component-plan.json'
        plan.write_text(json.dumps(dict(version=1, transport=transport, root=str(root), source=str(source), target=str(target),
                                        target_home=str(home), peer=str(args.peer), address=ready['addresses'][0],
                                        session=session_scope(alpha), beta=session_scope(beta))))
        test = SSH_DRIVER_TEST if transport == PRIVATE_SSH else DRIVER_TEST
        driver = owned.launch(args.driver, '--ignored', '--exact', test, '--nocapture', '--format=terse',
                              env=dict(owned.environment, KHOR_QA_SSH_COMPONENT_PLAN=str(plan)), group=True)
        lines = Lines(driver)
        until = time.monotonic() + 70  # fixture watchdog, never an operation/lease/resource gate
        result['phase'] = 'real-component'
        stages = []
        while result['component'] is None:
            line = lines.line(until)
            if line.startswith(b'KHOR_SSH_RECEIPT:'):
                row = json.loads(line[len(b'KHOR_SSH_RECEIPT:'):])
                rows = result.setdefault('receipt_observations', [])
                assert len(rows) < 9 and set(row) == {'query','class','elapsed_ms'}
                assert row['query'] == len(rows) and row['class'] in ('refused','delivered','unknown','other')
                assert type(row['elapsed_ms']) in (int,float) and row['elapsed_ms'] >= 0
                rows.append(row)
            elif line.startswith(b'KHOR_SSH_STAGE:'):
                stage = line[len(b'KHOR_SSH_STAGE:'):].decode('ascii')
                if stage not in ('input_confirmed', 'arm_cancel_read', 'cancelled_native_preserved'):
                    raise ValueError('unknown component stage')
                result['last_stage'] = stage
                stages.append(stage)
                if stages == ['input_confirmed']:
                    admitted = [row['at'] for row in gate.events
                                if row['event'] == 'admitted' and row['kind'] == 'Input']
                    assert len(admitted) == 1
                    wait_for_effect(effect, within=max(0, admitted[0]+8-time.monotonic()))
                    result['effect_observed_ms'] = (time.monotonic()-admitted[0])*1000
                    assert result['effect_observed_ms'] < 8000
                elif stages == ['input_confirmed', 'arm_cancel_read']:
                    entered, release = gate.pause_operation('Read', cursor=0)
                    driver.stdin.write(b'ARMED\n'); driver.stdin.flush()
                    assert entered.wait(.5), 'actual backend Read did not reach original barrier'
                    assert server.poll() is None and driver.poll() is None
                    driver.stdin.write(b'ARRIVED\n'); driver.stdin.flush()
                elif stages == ['input_confirmed', 'arm_cancel_read', 'cancelled_native_preserved']:
                    assert entered.hits == 1 and time.monotonic() < entered.deadline
                    result['held_read'] = dict(hits=entered.hits, backend_reply_observed=entered.reply is not None,
                                               native_preserved_before_release=True, released_within_original_barrier=True)
                    release.set()
                    driver.stdin.write(b'RELEASED\n'); driver.stdin.flush()
                else:
                    raise ValueError('unexpected component stage order')
            elif line.startswith(b'KHOR_SSH_COMPONENT:'):
                result['component'] = json.loads(line[len(b'KHOR_SSH_COMPONENT:'):])
        assert stages == ['input_confirmed', 'arm_cancel_read', 'cancelled_native_preserved']
        assert driver.wait(timeout=max(.001, until-time.monotonic())) == 0
        assert not gate.errors
        result['phase'] = 'before-stop-once-check'
        assert accepted(result['component'], gate.calls, effect.read_bytes(), transport)
    except Exception as error:
        errors.append(dict(phase=result['phase'], kind=error_class(error)))
    finally:
        if release is not None: release.set()
        result['phase_at_cleanup'] = result['phase']
        if driver is not None and driver.poll() is None:
            # Signal only the still-owned live process group, including its fixed helper.
            try: os.killpg(driver.pid, signal.SIGINT)
            except OSError: errors.append(dict(phase='cleanup', kind='driver_stop_failed'))
        # End only remembered synthetic sessions. Cleanup errors cannot skip the final evidence.
        for session in sessions:
            try:
                reply = owned.run(args.node, 'request', runtime,
                                  json.dumps({'End': {'session': session['id'], 'generation': session['generation']}}))
                assert reply['ok']
            except Exception as error:
                errors.append(dict(phase='end-owned-session', kind=error_class(error)))
        try:
            errors.extend(dict(phase='stop-owned-processes', kind=kind) for kind in owned.cleanup())
        except Exception as error:
            errors.append(dict(phase='stop-owned-processes', kind=error_class(error)))
        if gate is not None:
            try:
                gate.close()
                quiesce_until = time.monotonic()+3
                acquired = 0
                try:
                    for _ in range(4):
                        assert gate.slots.acquire(timeout=max(0, quiesce_until-time.monotonic()))
                        acquired += 1
                    result['runtime_gate_quiesced'] = True
                finally:
                    for _ in range(acquired): gate.slots.release()
            except Exception as error: errors.append(dict(phase='close-owned-gate', kind=error_class(error)))
        if lines is not None:
            try: (root / 'driver.stdout').write_bytes(lines.raw)
            except OSError: errors.append(dict(phase='save-private-log', kind='fixture_io_error'))
        try:
            calls = list(gate.calls) if gate is not None else None
            final_effect = effect.read_bytes() if effect.exists() else None
            result['original_input_dispatches'] = None if calls is None else sum(kind == 'Input' for kind, _ in calls)
            result['once_after_process_stop'] = final_effect == b'X'
            result['runtime_gate_errors'] = list(gate.errors) if gate is not None else None
            if gate is None or gate.errors or not accepted(result['component'], calls, final_effect, transport):
                errors.append(dict(phase='post-stop-once-check', kind='component_condition_failed'))
        except Exception as error:
            errors.append(dict(phase='post-stop-once-check', kind=error_class(error)))
        result['all_owned_processes_stopped'] = all(child.poll() is not None for child in owned.children)
        if not result['all_owned_processes_stopped']:
            errors.append(dict(phase='post-stop-once-check', kind='owned_process_still_running'))
        result['passed'] = not errors
        result['actual_ssh_verified'] = result['passed'] and transport == PRIVATE_SSH
        result['phase'] = 'complete'
        try:
            (root / 'summary.json').write_text(json.dumps(result, indent=2) + '\n')
        except OSError:
            errors.append(dict(phase='save-private-summary', kind='fixture_io_error'))
            result['passed'] = False
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('peer', 'node', 'host', 'driver'):
        parser.add_argument('--' + name, type=lambda value: Path(value).resolve(), required=True)
    parser.add_argument('--private-ssh', action='store_true', help='Explicit preprovisioned isolated OpenSSH environment; only fixed owned-test alias')
    parser.add_argument('--qa-home', type=Path, help='Existing private synthetic HOME; must already equal current HOME in private-ssh mode')
    parser.add_argument('--root', type=Path, required=True, help='new private directory; never reused')
    args = parser.parse_args()
    os.umask(0o077)
    try: result = run(args)
    except Exception as error:
        result = dict(passed=False, transport=PRIVATE_SSH if args.private_ssh else NOT_SSH, actual_ssh_verified=False,
                      errors=[dict(phase='fixture-initialization', kind=error_class(error))])
    print(json.dumps(result, separators=(',', ':')))
    return 0 if result['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
