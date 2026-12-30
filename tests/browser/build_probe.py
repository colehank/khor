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


def build(root, entry="proxy"):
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
    main = root / 'main.swift'
    policy = Path(__file__).resolve().parents[2] / 'apps/desktop/native/browser/OriginPolicy.swift'
    view = policy.with_name('BrowserView.swift')
    main.write_bytes((policy.with_name('main.swift') if entry == 'host' else Path(__file__).with_name({'view':'native_view.swift','data':'data_isolation.swift','retry':'retry_view.swift','native-proof':'retry_view.swift','component':'component_state.swift'}.get(entry,'webkit_proxy.swift'))).read_bytes())
    subprocess.run(['xcrun', 'swiftc', *(['-D','KHOR_NATIVE_PROOF'] if entry == 'native-proof' else []), '-swift-version', '5', '-target', platform.machine() + '-apple-macos14.0',
                    '-module-cache-path', str(root / 'module-cache'),
                    str(policy), str(view), str(main), '-o', str(binary)], check=True, env=env)
    print(binary)


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--entry', choices=('proxy', 'view', 'host', 'data', 'retry', 'native-proof', 'component'), default='proxy')
    args = parser.parse_args()
    build(args.root.resolve(), args.entry)
