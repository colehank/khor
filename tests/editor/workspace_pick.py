#!/usr/bin/env python3
"""Real GPUI row pointer events -> pinned Zed editor -> synthetic Git save.

Mac only: workspace_pick.py PEER ROUTE DESKTOP NEW_ROOT
DESKTOP must have its verified khor-zed sibling (editor,qa build).
Uses loopback, fresh identities, and a newly created synthetic Git repository.
"""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time
from workspace_image import wait_capture, complete_png

if not __debug__:
    raise RuntimeError('assertions must be enabled')
peer, route, desktop = [str(Path(arg).resolve()) for arg in sys.argv[1:4]]
root = Path(sys.argv[4]).resolve()
root.mkdir(mode=0o700)
os.umask(0o077)
children = []
cleaned_groups = set()
# Every process, including executor Git subprocesses, uses this disposable home.
# Do not inherit caller Git routing/configuration or credential helpers.
fixture_env = {key: value for key, value in os.environ.items() if not key.startswith('GIT_')}
fixture_env.update(HOME=str(root), TMPDIR=str(root), GIT_CONFIG_GLOBAL=os.devnull,
                   GIT_CONFIG_NOSYSTEM='1', GIT_TERMINAL_PROMPT='0')


def run(binary, *args):
    result = subprocess.run([binary, *map(str, args)], capture_output=True, timeout=15, check=True, env=fixture_env)
    return json.loads(result.stdout.splitlines()[-1]) if result.stdout else None


def signal_group(group, action):
    try:
        os.killpg(group, action)
        return True
    except ProcessLookupError:
        return False


def group_alive(group):
    return signal_group(group, 0)


def stop(child):
    # Every child owns a new session. Never signal by executable name or a
    # caller's process group; also reap the adjacent khor-zed descendant.
    if child.pid in cleaned_groups:
        return True
    forced = False
    for action, within in ((signal.SIGINT, 15), (signal.SIGTERM, 5), (signal.SIGKILL, 5)):
        if group_alive(child.pid):
            signal_group(child.pid, action)
        try:
            child.wait(timeout=within)
            break
        except subprocess.TimeoutExpired:
            forced = True
    child.wait(timeout=5)
    if group_alive(child.pid):
        signal_group(child.pid, signal.SIGTERM)
        deadline = time.monotonic() + 5
        while group_alive(child.pid) and time.monotonic() < deadline:
            time.sleep(.05)
        if group_alive(child.pid):
            forced = True
            signal_group(child.pid, signal.SIGKILL)
            deadline = time.monotonic() + 5
            while group_alive(child.pid) and time.monotonic() < deadline:
                time.sleep(.05)
    if group_alive(child.pid):
        raise RuntimeError('owned descendant cleanup not confirmed')
    cleaned_groups.add(child.pid)
    return not forced


def wait_report(report, child, condition, within=40, deadline=None):
    deadline = min(time.monotonic()+within,deadline) if deadline is not None else time.monotonic()+within
    while time.monotonic() < deadline:
        assert child.poll() is None, 'desktop exited; see owned stderr log'
        try:
            value = json.loads(report.read_bytes())
            if condition(value):
                return value
        except (FileNotFoundError, json.JSONDecodeError):
            pass
        time.sleep(.05)
    raise TimeoutError('desktop acceptance state not confirmed; see owned report/log')


try:
    owner, visitor = root / 'owner', root / 'visitor'
    oid, vid = [run(peer, 'init', path)['id'] for path in (owner, visitor)]
    run(peer, 'pair', owner, vid)
    run(peer, 'pair', visitor, oid)
    repo = root / 'repo'
    repo.mkdir()
    subprocess.run(['git', 'init', '--template=', '-q', str(repo)], check=True, timeout=15, env=fixture_env)
    (repo / 'one.txt').write_text('khor-editor-sample\n')
    subprocess.run(['git', '-C', str(repo), 'add', 'one.txt'], check=True, timeout=15, env=fixture_env)
    subprocess.run(['git', '-C', str(repo), 'diff', '--exit-code', '--', 'one.txt'], check=True, timeout=15, env=fixture_env)
    (repo / 'folder').mkdir()
    run(peer, 'publish-resource', owner, 'workspace', 'repo', repo)
    log = (root / 'provider.stderr').open('wb')
    provider = subprocess.Popen([route, 'serve', str(owner), '127.0.0.1:0'], stdout=subprocess.PIPE, stderr=log, env=fixture_env, start_new_session=True)
    log.close()
    children.append(provider)
    assert select.select([provider.stdout], [], [], 15)[0]
    address = json.loads(provider.stdout.readline())['addresses'][0]
    run(peer, 'grant-resource', owner, 'workspace', 'repo', vid, 300000)
    catalog = run(peer, 'catalog', visitor, '127.0.0.1:0', oid, address)['reply']
    generation = next(entry['generation'] for entry in catalog['entries'] if entry['kind'] == 'workspace')

    def launch(name, batch):
        lab = root / name
        lab.mkdir()
        runtime = lab / 'runtime'
        runtime.mkdir()
        report, commands = lab / 'report.json', lab / 'commands.json'
        commands.write_text('{}')
        errors = (lab / 'stderr').open('wb')
        child = subprocess.Popen([desktop, '--node-data', str(runtime), '--acceptance-report', str(report),
                                  '--acceptance-commands', str(commands), '--editor-node', oid,
                                  '--editor-workspace', 'repo', '--editor-generation', generation,
                                  '--editor-batch', batch, '--editor-identity', str(visitor),
                                  '--editor-bind', '127.0.0.1:0', '--editor-hint', address,
                                  '--editor-exercise', 'true', '--acceptance-image', str(lab / 'workbench.png')], stderr=errors, start_new_session=True,
                                 env={'HOME': str(lab), 'TMPDIR': str(lab), 'PATH': '/usr/bin:/bin:/usr/sbin:/sbin',
                                      'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_NOSYSTEM': '1', 'GIT_TERMINAL_PROMPT': '0'})
        errors.close()
        children.append(child)
        return child, report, commands

    negative, report, _ = launch('edit-only', 'not-enabled')
    state = wait_report(report, negative, lambda value: value.get('workspace', {}).get('error'))
    assert state['task_count'] == 0 and state['workspace']['rows'] == []
    assert (repo / 'one.txt').read_text() == 'khor-editor-sample\n'
    assert stop(negative), "negative-control desktop did not stop normally"
    batch = run(peer, 'workspace-discovery', owner, 'repo', vid, 'on')['batch']
    child, report, commands = launch('authorized', batch)
    state = wait_report(report, child, lambda value: value.get('workspace', {}).get('verified'))
    assert state['workspace']['rows'] == ['directory', 'file'] and state['task_count'] == 0

    def command(serial, value, pointers=0):
        pending = commands.with_suffix('.pending')
        pending.write_text(json.dumps({'serial': serial, 'workspace': value}))
        pending.replace(commands)
        return wait_report(report, child, lambda state: state['command_serial'] >= serial and state['workspace']['pointer_dispatches'] >= pointers)

    # These commands inject real GPUI pointer down/up at the painted row bounds.
    # The directory row has no handler and must never create an editor task.
    state = command(1, {'click': 0}, pointers=1)
    assert state['task_count'] == 0
    command(2, {'click': 1}, pointers=2)
    editor_deadline=time.monotonic()+60
    state = wait_report(report, child, lambda value: value.get('result') == '编辑窗口已关闭', within=60,deadline=editor_deadline)
    assert state['task_count'] == 1 and not state['workspace']['editor_active']
    assert (repo / 'one.txt').read_text() == '界面验收\nkhor-editor-sample\n'
    # Image encoding and no-clobber publication run asynchronously after the
    # editor task completes. Keep the owned desktop and original authority alive
    # until the SAME original 60-second window confirms completed publication.
    image=root/'authorized'/'workbench.png'
    state=wait_capture(report,child,image,editor_deadline,state['workspace']['epoch'])
    verified=subprocess.run([desktop,'--verify-image',str(image)],capture_output=True,
                            timeout=max(.001,editor_deadline-time.monotonic()),env=fixture_env)
    assert verified.returncode==0, 'owned workbench PNG decode verification failed'
    assert time.monotonic()<editor_deadline, 'original editor/image deadline expired'
    run(peer, 'workspace-discovery', owner, 'repo', vid, 'off')
    command(3, {'refresh': True})
    state = wait_report(report, child, lambda value: value.get('workspace', {}).get('error'))
    assert state['workspace']['rows'] == ['directory', 'file']
    assert not state['workspace']['verified'] and state['task_count'] == 1
    command(4, {'click': 1}, pointers=3)
    state = wait_report(report, child, lambda value: value['command_serial'] >= 4)
    assert state['task_count'] == 1 and not state['workspace']['editor_active']
    assert (repo / 'one.txt').read_text() == '界面验收\nkhor-editor-sample\n'
    assert complete_png(image), 'previously confirmed owned PNG disappeared or changed'
finally:
    cleanup_errors = []
    for child in reversed(children):
        try:
            if not stop(child):
                cleanup_errors.append('owned process required forced termination')
        except (OSError, subprocess.TimeoutExpired, RuntimeError):
            cleanup_errors.append('owned process cleanup not confirmed')
    assert not cleanup_errors, cleanup_errors
print(json.dumps({'passed': True, 'pointer_path': 'GPUI', 'task_count': 1, 'old_rows_retained': True}))
