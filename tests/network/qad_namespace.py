#!/usr/bin/env python3
"""Run QAD controls with synthetic interfaces in private Linux net namespaces.

Never configures the host namespace; refusal to isolate is a hard failure.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

if not __debug__:
    raise RuntimeError('run without Python -O')


def system_tool(name, require_root_owner=True):
    for directory in ['/usr/bin', '/usr/sbin', '/bin', '/sbin']:
        path = (Path(directory) / name).resolve()
        if path.parent not in [Path('/usr/bin'), Path('/usr/sbin'), Path('/bin'), Path('/sbin')]:
            continue
        if path.is_file():
            metadata = path.stat()
            if (not require_root_owner or metadata.st_uid == 0) and not metadata.st_mode & 0o022:
                return str(path)
    raise RuntimeError('trusted platform tool unavailable: ' + name)


def inside(arguments):
    parent_namespace, owner_uid, owner_gid, backend, ipv6, *command = arguments
    if os.stat('/proc/self/ns/net').st_ino == int(parent_namespace):
        raise RuntimeError('refusing to configure the host network namespace')
    ip = system_tool('ip', require_root_owner=backend == 'sudo')
    operations = [
        ['link', 'set', 'lo', 'up'],
        ['link', 'add', 'qad0', 'type', 'veth', 'peer', 'name', 'qad1'],
        ['addr', 'add', '10.77.0.1/24', 'dev', 'qad0'],
        ['link', 'set', 'qad0', 'up'],
        ['link', 'set', 'qad1', 'up'],
    ]
    if ipv6 == '1':
        operations.append(['-6', 'addr', 'add', 'fd7a:115c:a1e0::1/64', 'dev', 'qad0', 'nodad'])
    for operation in operations:
        subprocess.run([ip, *operation], check=True, capture_output=True, timeout=5)
    # sudo is only a fallback for CI images that forbid unprivileged userns.
    # Drop back to the invoking user before creating data or running binaries.
    if backend == 'sudo':
        os.setgroups([])
        os.setgid(int(owner_gid))
        os.setuid(int(owner_uid))
    print(json.dumps({'private_qad_namespace': True, 'synthetic_ipv6_ula': ipv6 == '1'}), flush=True)
    os.execv(command[0], command)


def main(arguments):
    if sys.platform != 'linux' or not (len(arguments) == 4 or arguments[4:] == ['--allow-ci-sudo']):
        raise RuntimeError('usage on Linux: qad_namespace.py PEER RELAY OBSERVER NEW_ROOT [--allow-ci-sudo]')
    allow_sudo = arguments[4:] == ['--allow-ci-sudo']
    peer, relay, observer = [str(Path(p).resolve()) for p in arguments[:3]]
    root = Path(arguments[3]).resolve()
    os.umask(0o077)
    root.mkdir(mode=0o700)
    unshare, python = system_tool('unshare'), system_tool('python3')
    probe = subprocess.run([unshare, '--user', '--map-root-user', '--net', python, '-I', '-S', '-c', 'pass'], capture_output=True, timeout=5)
    if probe.returncode == 0:
        prefix, backend = [unshare, '--user', '--map-root-user', '--net'], 'user'
    else:
        if not (allow_sudo and os.environ.get('GITHUB_ACTIONS') == 'true'
                and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'):
            raise RuntimeError('private userns unavailable; sudo is restricted to explicit GitHub-hosted CI opt-in')
        prefix, backend = [system_tool('sudo'), '-n', '--', unshare, '--net'], 'sudo'
    namespace = str(os.stat('/proc/self/ns/net').st_ino)
    script = str(Path(__file__).resolve())
    qad = str(Path(__file__).with_name('qad.py').resolve())
    for name, ipv6 in [('dual-stack', '1'), ('without-global-ipv6', '0')]:
        command = [python, '-I', '-S', qad, peer, relay, observer, str(root / name)]
        if ipv6 == '0':
            command.append('--without-global-ipv6')
        subprocess.run([*prefix, python, '-I', '-S', script, '--inside', namespace,
                        str(os.getuid()), str(os.getgid()), backend, ipv6, *command],
                       check=True, timeout=120)


if __name__ == '__main__':
    if sys.argv[1:2] == ['--inside']:
        inside(sys.argv[2:])
    else:
        main(sys.argv[1:])
