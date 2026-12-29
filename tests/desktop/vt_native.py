#!/usr/bin/env python3
"""macOS logged-in desktop QA; builds explicitly or checks supplied QA binaries.

All subprocess/window behavior is delegated to existing owned fixture harnesses.
No global input, screen recording, user sessions, or installed Khor is accessed.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root', type=Path, help='new private evidence directory')
    parser.add_argument('--bin-dir', type=Path, help='existing explicit qa + ghostty-vt build')
    args = parser.parse_args()
    if not __debug__:
        parser.error('run without Python -O')
    if platform.system() != 'Darwin':
        parser.error('requires a logged-in macOS GUI session')
    source = Path(__file__).resolve().parents[2]
    root = args.root.resolve()
    os.umask(0o077)
    root.mkdir(mode=0o700)
    features = 'khor-desktop/qa,khor-desktop/ghostty-vt'
    build = ['cargo', 'build', '--locked', '-p', 'khor-desktop', '-p', 'khor-node',
             '-p', 'khor-session-host', '--features', features,
             '--target-dir', str(root / 'target')]
    bins = args.bin_dir.resolve() if args.bin_dir else root / 'target/debug'
    manifest = {'requested_features': features, 'build_command': build if not args.bin_dir else None,
                'binary_source': 'supplied' if args.bin_dir else 'built', 'completed': [],
                'manual_ime': 'pending; synthetic EntityInputHandler events are not OS IME acceptance',
                'passed': False}
    evidence = root / 'vt-native.json'
    try:
        if not args.bin_dir:
            subprocess.run(build, cwd=source, check=True)
        for name in ('khor-desktop', 'khor-node', 'khor-session-host'):
            if not (bins / name).is_file():
                raise RuntimeError(f'missing binary: {name}')
        memory = root / 'owned-memory'
        subprocess.run(['xcrun', 'clang', '-O2', str(source / 'tests/desktop/owned-memory.c'),
                        '-o', str(memory)], check=True)
        for case in ('grids', 'raw', 'grid_performance'):
            case_root = root / case
            command = [sys.executable, str(source / f'tests/desktop/{case}.py'),
                       str(bins), str(case_root)]
            if case == 'grid_performance':
                command.append(str(memory))
            subprocess.run(command, cwd=source, check=True)
            reports = []
            for path in case_root.glob('*.json'):
                value = json.loads(path.read_text())
                if isinstance(value, dict) and 'active_session' in value and 'pid' in value:
                    if value.get('terminal_engine') != 'libghostty-vt':
                        raise RuntimeError(f'{case}: actual QA binary does not report libghostty-vt')
                    reports.append(path.name)
            if not reports:
                raise RuntimeError(f'{case}: missing native window engine evidence')
            manifest['completed'].append({'case': case, 'engine_reports': reports})
            evidence.write_text(json.dumps(manifest, indent=2) + '\n')
        manifest['passed'] = True
    finally:
        evidence.write_text(json.dumps(manifest, indent=2) + '\n')
    print(json.dumps(manifest))


if __name__ == '__main__':
    main()
