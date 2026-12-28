#!/usr/bin/env python3
"""Run the real local Shell → desktop model → installed Markdown helper contract."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'tests' / 'runtime'))
from verify import Lab, wait_for


def host_exited(pid):
    if type(pid) is not int or pid <= 1:
        raise RuntimeError('invalid private test Host PID')
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def main():
    if not __debug__:
        raise SystemExit('run without Python -O')
    if os.name != 'posix':
        raise SystemExit('requires a Unix PTY')
    parser = argparse.ArgumentParser()
    parser.add_argument('--pressure', action='store_true', help='also run trusted-local helper fault cases')
    parser.add_argument('--macos-gpui', type=Path, metavar='NEW_DIRECTORY',
                        help='run the macOS QA windows after this PTY test')
    options = parser.parse_args()
    if options.macos_gpui:
        if sys.platform != 'darwin':
            parser.error('--macos-gpui requires macOS')
        if options.macos_gpui.is_symlink() or options.macos_gpui.exists():
            parser.error('provide a fresh private window test directory')
    # An integration test can relink target/debug/khor-desktop. Keep QA on
    # macOS and always build the final window binary after the PTY test.
    features = 'qa,markdown-export' if sys.platform == 'darwin' else 'markdown-export'
    target = ROOT / os.environ.get('CARGO_TARGET_DIR', 'target') / 'debug'
    subprocess.run(['cargo', 'build', '--locked', '-p', 'khor-node', '-p', 'khor-session-host',
                    '-p', 'khor-markdown-export', '--bins'], cwd=ROOT, check=True)
    binary = target / 'khor-markdown-export'
    with tempfile.TemporaryDirectory(prefix='markdown-pty-') as temp:
        base = Path(temp).resolve()
        subprocess.run([sys.executable, str(ROOT / 'plugins/markdown-export/package.py'),
                        str(binary), str(base / 'package')], check=True)
        fault = base / 'fault-script'
        if options.pressure:
            # One process. No descendant can retain a pipe or outlive this PID.
            fault.write_text("""#!/bin/sh
set -eu
IFS= read -r input
printf '%s\\n' "$input" > request.json
printf '%s\\n' "$$" > started
if [ -e fail ]; then exit 39; fi
if [ -e crash ]; then kill -TERM "$$"; fi
if [ -e hold ]; then
    while [ ! -e release ]; do :; done
    printf '%s\\n' '{"ok":true,"protocol_version":1,"output":"# Khor export\\n\\n````\\nEXPORT-THIS\\n````\\n"}'
    exit 0
fi
exec /bin/sleep 15
""")
            subprocess.run([sys.executable, str(ROOT / 'plugins/markdown-export/package.py'),
                            str(fault), str(base / 'fault')], check=True)
        lab = Lab(base / 'runtime', target / 'khor-node', target / 'khor-session-host')
        try:
            lab.start()
            lab.ready()
            session = lab.create(args=['-c', "printf 'NEVER-EXPORT\\nEXPORT-THIS\\nNEVER-EXPORT\\n'; "
                                       "while IFS= read -r value; do printf 'ACK-%s\\n' \"$value\"; done"])
            lab.until_text(session, 'EXPORT-THIS')
            env = dict(os.environ, KHOR_MARKDOWN_LAB=str(base), KHOR_MARKDOWN_ID=session['id'],
                       KHOR_MARKDOWN_DIGEST=hashlib.sha256(binary.read_bytes()).hexdigest())
            env.pop('KHOR_MARKDOWN_FAULT_DIGEST', None)
            if options.pressure:
                env['KHOR_MARKDOWN_FAULT_DIGEST'] = hashlib.sha256(fault.read_bytes()).hexdigest()
            subprocess.run(['cargo', 'test', '--locked', '-p', 'khor-desktop',
                            '--features', features, '--test', 'markdown',
                            '--', '--ignored', '--nocapture', 'markdown_live_session'], cwd=ROOT, check=True, env=env)
            assert (base / 'approved.md').read_text().splitlines()[3] == 'EXPORT-THIS'
            assert not (base / 'revoked.md').exists()
            if options.pressure:
                assert (base / 'pressure.complete').is_file()
            else:
                assert lab.input(session, 1, "STILL-LIVE\n")['state'] == 'delivered'
                lab.until_text(session, 'ACK-STILL-LIVE')
        finally:
            lab.cleanup()
            # End acknowledges shutdown before the Host writes final.json.
            # Keep the private directory alive until the writer has exited.
            for owned in lab.sessions:
                wait_for(lambda: host_exited(owned['host_pid']))
        final = json.loads((lab.root / 'sessions' / session['id'] / 'final.json').read_text())
        assert final['exited']
        acks = [line for line in bytes(final['bytes']).splitlines() if line.startswith(b'ACK-')]
        assert len(acks) == len(set(acks)) == (11 if options.pressure else 1), acks
    print('Local PTY, preview, controller rotation, cancellation, save, revoke and input passed')
    if options.macos_gpui:
        subprocess.run(['cargo', 'build', '--locked', '-p', 'khor-cli', '--bin', 'khor-cli'],
                       cwd=ROOT, check=True)
        subprocess.run(['cargo', 'build', '--locked', '-p', 'khor-desktop',
                        '--features', features, '--bin', 'khor-desktop'], cwd=ROOT, check=True)
        subprocess.run([sys.executable, str(ROOT / 'tests/desktop/sessions.py'),
                        str(target), str(options.macos_gpui.resolve()), '--markdown'],
                       cwd=ROOT, check=True)


if __name__ == '__main__':
    main()
