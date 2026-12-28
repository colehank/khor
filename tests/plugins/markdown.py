#!/usr/bin/env python3
"""End-to-end independent package test on Unix, without linking it to Host."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[2]
PLUGIN = ROOT / 'plugins' / 'markdown-export'


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--linux-sandbox', action='store_true')
    args = parser.parse_args()
    if os.name != 'posix' or (args.linux_sandbox and sys.platform != 'linux'):
        raise SystemExit('requested Markdown test requires a supported Unix builder')
    build = subprocess.run(
        ['cargo', 'build', '--locked', '-p', 'khor-markdown-export',
         '--bin', 'khor-markdown-export', '--message-format=json'],
        cwd=ROOT, capture_output=True, text=True,
    )
    if build.returncode:
        raise SystemExit(build.stderr[-2000:] + build.stdout[-2000:])
    binary, = [item['executable'] for item in map(json.loads, build.stdout.splitlines())
               if item.get('executable') and item['target']['name'] == 'khor-markdown-export']
    with tempfile.TemporaryDirectory(prefix='markdown-') as temp:
        env = os.environ.copy()
        for name, version in [('PACKAGE', '0.1.0'), ('UPGRADE', '0.2.0')]:
            path = os.path.join(temp, name)
            subprocess.run([sys.executable, str(PLUGIN / 'package.py'), binary, path,
                            '--version', version], check=True, cwd=ROOT)
            env['KHOR_MARKDOWN_' + name] = path

        features = 'markdown-export' + (',linux-sandbox' if args.linux_sandbox else '')
        result = subprocess.run(
            ['cargo', 'test', '--locked', '-p', 'khor-host', '--features', features,
             '--test', 'markdown', '--', '--include-ignored'],
            cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE,
        )
        print(result.stdout)
        result.check_returncode()
        if 'test standalone_package_lifecycle ... ok' not in result.stdout:
            raise SystemExit('standalone package test did not execute')
        print('verified', 'linux-sandbox' if args.linux_sandbox else 'trusted-local')


if __name__ == '__main__':
    main()
