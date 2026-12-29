#!/usr/bin/env python3
"""Check an extracted package against an explicit material manifest; no execution."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
from materials import inventory


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def safe_file(root, name):
    root = root.resolve()
    p = PurePosixPath(name)
    if not name or p.is_absolute() or '..' in p.parts or str(p) != name:
        raise ValueError('invalid relative material path')
    q = root / name
    if any((root / Path(*p.parts[:i])).is_symlink() for i in range(1, len(p.parts) + 1)):
        raise ValueError('symlink material path')
    if not q.is_file():
        raise ValueError('missing material: ' + name)
    return q


def check(root, manifest, source_root):
    if manifest['schema'] != 1 or manifest['stage'] not in ('candidate', 'distribution'):
        raise ValueError('unsupported manifest')
    if manifest['locks'] != inventory(source_root)['locks']:
        raise ValueError('lock inventory differs')
    expected = manifest['files']
    actual = set()
    for p in root.rglob('*'):
        if p.is_symlink():
            raise ValueError('symlink in package')
        if p.is_file():
            actual.add(p.relative_to(root).as_posix())
    if actual != set(expected):
        raise ValueError('package file set differs')
    for name, sha in expected.items():
        if digest(safe_file(root, name)) != sha:
            raise ValueError('package hash differs: ' + name)
    unresolved = manifest['unresolved']
    components = manifest['components']
    if not components or not manifest['platform'] or not manifest['features'] or not manifest['source_commit']:
        raise ValueError('missing build identity')
    assigned = set()
    for c in components:
        if c['kind'] not in ('cargo', 'native', 'system', 'resource') or not c['source']:
            raise ValueError('missing component provenance')
        for name in c['files']:
            if name not in expected or name in assigned:
                raise ValueError('unowned or multiply owned file')
            assigned.add(name)
        for name in c['license_files']:
            if name not in expected:
                raise ValueError('license is not in package')
        if manifest['stage'] == 'distribution' and (c['status'] != 'reviewed' or not c['license_files']):
            raise ValueError('unreviewed component material')
    if assigned != set(expected):
        raise ValueError('package has unattributed files')
    if manifest['stage'] == 'distribution':
        if unresolved or not manifest['evidence']:
            raise ValueError('distribution has unresolved material or no evidence')
        for kind in ('resolved_graph', 'native_links', 'resource_scan', 'build', 'tests', 'approval', 'rollback'):
            row = manifest['evidence'].get(kind)
            if not row or digest(safe_file(source_root, row['path'])) != row['sha256']:
                raise ValueError('missing or altered evidence: ' + kind)
    return {'stage': manifest['stage'], 'files': len(expected), 'unresolved': unresolved,
            'limit': 'integrity and completeness declarations only; no legal or behavioral approval'}


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('package', type=Path)
    p.add_argument('manifest', type=Path)
    p.add_argument('--source-root', type=Path, default=Path(__file__).resolve().parents[2])
    args = p.parse_args()
    try:
        print(json.dumps(check(args.package.resolve(), json.loads(args.manifest.read_text()), args.source_root.resolve())))
    except (ValueError, KeyError, TypeError, OSError) as e:
        p.exit(1, str(e) + '\n')
