#!/usr/bin/env python3
"""Read captured Cargo evidence; never build, download, or approve licenses."""
import argparse
import hashlib
import json
from pathlib import Path


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def inventory(metadata_raw, messages_raw):
    metadata = json.loads(metadata_raw)
    packages = {p['id']: p for p in metadata['packages']}
    if metadata.get('resolve') is None:
        raise ValueError('resolved metadata required')
    rows = {}
    finished = False
    for line in messages_raw.splitlines():
        event = json.loads(line)
        if finished:
            raise ValueError('events after build-finished')
        if event.get('reason') == 'build-finished':
            if event.get('success') is not True:
                raise ValueError('build did not succeed')
            finished = True
            continue
        if event.get('reason') != 'compiler-artifact':
            continue
        identity = event['package_id']
        if identity not in packages:
            raise ValueError('artifact missing from metadata')
        p = packages[identity]
        # Package IDs and manifest paths can contain private absolute directories.
        key = (p['name'], p['version'], p.get('source'))
        if key in rows and rows[key]['identity'] != identity:
            raise ValueError('ambiguous package identity')
        row = rows.setdefault(key, {'identity': identity, 'name': p['name'],
            'version': p['version'], 'source': ('sha256:' + digest(p['source'].encode()) if p.get('source') else None),
            'license_declaration': p.get('license'), 'materials': [], 'artifacts': [],
            'status': 'unreviewed'})
        row['artifacts'].append({'kind': event['target']['kind'],
            'name': event['target']['name'], 'features': event.get('features', []),
            'test': event.get('profile', {}).get('test', False)})
    if not finished or not rows:
        raise ValueError('complete successful build with compiler artifacts required')
    for row in rows.values():
        p = packages.pop(row.pop('identity'))
        root = Path(p['manifest_path']).parent.resolve()
        names = {x.name for x in root.iterdir() if x.is_file()
                 and x.name.upper().startswith(('LICENSE', 'NOTICE', 'COPYING', 'COPYRIGHT'))}
        if p.get('license_file'):
            names.add(p['license_file'])
        unavailable = False
        for name in sorted(names):
            path = (root / name).resolve()
            if not path.is_relative_to(root) or not path.is_file():
                unavailable = True
                continue
            raw = path.read_bytes()
            row['materials'].append({'path': path.relative_to(root).as_posix(),
                'sha256': digest(raw), 'text': raw.decode('utf-8')})
        row['unresolved'] = ['license and NOTICE applicability requires review',
            'native links, resources and local modifications require separate evidence']
        if unavailable:
            row['unresolved'].append('declared license material missing or outside package; manual collection required')
        if not row['materials']:
            row['unresolved'].append('no package-root license material collected')
    return {'schema': 1, 'scope': 'observed compiler artifacts; not linked or packaged SBOM',
        'evidence': {'metadata_sha256': digest(metadata_raw), 'messages_sha256': digest(messages_raw)},
        'packages': sorted(rows.values(), key=lambda r: (r['name'], r['version'], r['source'] or ''))}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('metadata', type=Path)
    parser.add_argument('messages', type=Path)
    args = parser.parse_args()
    print(json.dumps(inventory(args.metadata.read_bytes(), args.messages.read_bytes()), indent=2))
