#!/usr/bin/env python3
"""Run the real local Shell → desktop model → installed Markdown helper contract."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'tests' / 'runtime'))
from verify import Lab


def main():
    if os.name != 'posix':
        raise SystemExit('requires a Unix PTY')
    target = ROOT / os.environ.get('CARGO_TARGET_DIR', 'target') / 'debug'
    subprocess.run(['cargo', 'build', '--locked', '-p', 'khor-node', '-p', 'khor-session-host',
                    '-p', 'khor-markdown-export', '--bins'], cwd=ROOT, check=True)
    binary = target / 'khor-markdown-export'
    with tempfile.TemporaryDirectory(prefix='markdown-pty-') as temp:
        base = Path(temp).resolve()
        subprocess.run([sys.executable, str(ROOT / 'plugins/markdown-export/package.py'),
                        str(binary), str(base / 'package')], check=True)
        lab = Lab(base / 'runtime', target / 'khor-node', target / 'khor-session-host')
        try:
            lab.start()
            lab.ready()
            session = lab.create(args=['-c', "printf 'NEVER-EXPORT\\nEXPORT-THIS\\nNEVER-EXPORT\\n'; exec /bin/cat"])
            lab.until_text(session, 'EXPORT-THIS')
            env = dict(os.environ, KHOR_MARKDOWN_LAB=str(base), KHOR_MARKDOWN_ID=session['id'],
                       KHOR_MARKDOWN_DIGEST=hashlib.sha256(binary.read_bytes()).hexdigest())
            subprocess.run(['cargo', 'test', '--locked', '-p', 'khor-desktop',
                            '--features', 'markdown-export', '--test', 'markdown',
                            '--', '--ignored', 'markdown_live_session'], cwd=ROOT, check=True, env=env)
            assert (base / 'approved.md').read_text().splitlines()[3] == 'EXPORT-THIS'
            assert not (base / 'revoked.md').exists()
            assert lab.input(session, 1, "STILL-LIVE\n")['state'] == 'delivered'
            lab.until_text(session, 'STILL-LIVE')
        finally:
            lab.cleanup()
    print('Local PTY, preview, controller rotation, cancellation, save, revoke and input passed')


if __name__ == '__main__':
    main()
