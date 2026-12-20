#!/usr/bin/env python3
"""Build only the tiny native API probe in an exclusive macOS directory."""
import argparse
import os
from pathlib import Path
import plistlib
import platform
import secrets
import subprocess
import sys
sys.dont_write_bytecode = True


def build(root):
    assert sys.platform == 'darwin', 'requires macOS SDK'
    assert root.is_dir() and not root.is_symlink()
    assert root.stat().st_uid == os.getuid() and root.stat().st_mode & 0o077 == 0
    bundle = root / 'ProxyProbe.app'
    binary = bundle / 'Contents' / 'MacOS' / 'probe'
    binary.parent.mkdir(parents=True, mode=0o700, exist_ok=False)
    with (bundle / 'Contents' / 'Info.plist').open('xb') as handle:
        plistlib.dump({'CFBundleIdentifier': 'cloud.khor.rebuild.proxy-probe.' + secrets.token_hex(8),
                      'CFBundleExecutable': 'probe', 'CFBundlePackageType': 'APPL',
                      'LSMinimumSystemVersion': '14.0', 'LSUIElement': True,
                      'NSAppTransportSecurity': {'NSAllowsArbitraryLoadsInWebContent': True}}, handle)
    env = os.environ.copy()
    temporary = root / 'tmp'
    temporary.mkdir(mode=0o700)
    env['TMPDIR'] = str(temporary)
    subprocess.run(['xcrun', 'swiftc', '-swift-version', '5', '-target', platform.machine() + '-apple-macos14.0',
                    '-module-cache-path', str(root / 'module-cache'),
                    str(Path(__file__).with_name('webkit_proxy.swift')), '-o', str(binary)], check=True, env=env)
    print(binary)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--root', type=Path, required=True)
    build(parser.parse_args().root.resolve())
