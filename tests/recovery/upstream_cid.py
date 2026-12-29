#!/usr/bin/env python3
"""Replay the published Noq CID-loss regression in a new private test workspace."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--crate', required=True, type=Path)
    parser.add_argument('--lab', required=True, type=Path)
    parser.add_argument('--fetch', action='store_true', help='fetch the published lockfile dependencies first')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    lock = (root / 'tools/architecture/upstream-audit/Cargo.lock').read_text()
    rows = [row for row in lock.split('[[package]]')
            if re.search(r'^name = "noq-proto"$', row, re.M)
            and re.search(r'^version = "1.7.0"$', row, re.M)]
    require(len(rows) == 1, 'review the CID fixture before changing Noq version')
    expected = re.search(r'^checksum = "([a-f0-9]{64})"$', rows[0], re.M)
    require('source = "registry+https://github.com/rust-lang/crates.io-index"' in rows[0],
            'CID audit fixture must remain the published registry dependency')
    require(expected is not None, 'CID audit fixture requires a registry checksum')
    archive = args.crate.read_bytes()
    checksum = hashlib.sha256(archive).hexdigest()
    require(checksum == expected[1], 'standard Noq archive checksum mismatch')
    os.umask(0o077)
    lab = args.lab.absolute()
    lab.mkdir(mode=0o700)  # Refuse reuse, symlinks, and overwriting another task.
    (lab / 'OWNERSHIP').write_text('private upstream CID regression workspace\n')
    source = lab / 'source'
    source.mkdir(mode=0o700)
    total = 0
    with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as package:
        for member in package:
            relative = PurePosixPath(member.name).relative_to('noq-proto-1.7.0')
            require('..' not in relative.parts and not relative.is_absolute(), 'unsafe archive path')
            if member.isdir():
                continue
            require(member.isfile(), 'non-regular archive member')
            total += member.size
            require(total <= 16 * 1024 * 1024, 'unexpected package size')
            destination = source / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(package.extractfile(member).read())
    test = source / 'src/tests/multipath.rs'
    original = test.read_text()
    begin = original.index('fn regression_delayed_path_cids_blocked()')
    begin = original.index('    pair.open_path(', begin)
    end = original.index('\n\n', begin)
    block = original[begin:end]
    require('.expect_err("expected RemoteCidsExhausted error");' in block, 'upstream fixture changed')
    block = block.replace('    pair.open_path(', '    let observed_error = pair.open_path(', 1)
    block += '\n    assert_matches!(observed_error, crate::PathError::RemoteCidsExhausted);'
    test.write_text(original[:begin] + block + original[end:])
    # Only strengthen the existing test assertion. No Noq implementation changes.
    (lab / 'tmp').mkdir(mode=0o700)
    env = dict(os.environ, TMPDIR=str(lab / 'tmp'),
               CARGO_TARGET_DIR=os.environ.get('CARGO_TARGET_DIR', str(lab / 'target')))
    env.setdefault('CARGO_BUILD_JOBS', '8')
    if args.fetch:
        subprocess.run(['cargo', 'fetch', '--locked', '--manifest-path', str(source / 'Cargo.toml')],
                       env=env, check=True)
    name = 'tests::multipath::regression_delayed_path_cids_blocked'
    with (lab / 'test.log').open('wb') as log:
        result = subprocess.run(['cargo', 'test', '--offline', '--locked', '--manifest-path',
                                 str(source / 'Cargo.toml'), '--lib', name, '--', '--exact'],
                                env=env, stdout=log, stderr=subprocess.STDOUT)
    output = (lab / 'test.log').read_text()
    require(result.returncode == 0, 'upstream CID regression failed; inspect private test.log')
    require('running 1 test' in output and '1 passed; 0 failed' in output,
            'the exact upstream regression did not execute')
    record = {'crate': 'noq-proto', 'version': '1.7.0', 'checksum': checksum,
              'lockfile': 'tools/architecture/upstream-audit/Cargo.lock',
              'source': 'registry+https://github.com/rust-lang/crates.io-index',
              'test': name, 'exact_error': 'RemoteCidsExhausted',
              'implementation_changed': False, 'tests_passed': 1,
              'scope': 'real Noq protocol handshake/datagram-loss fixture; not a PTY test'}
    (lab / 'result.json').write_text(json.dumps(record, indent=2) + '\n')
    print(json.dumps(record))


if __name__ == '__main__':
    main()
