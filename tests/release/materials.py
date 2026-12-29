#!/usr/bin/env python3
"""Offline lock inventory, not a resolved build graph or license approval."""
import hashlib
import json
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[2]
LOCKS = ('Cargo.lock', 'apps/desktop/zed/component.lock',
         'tools/architecture/upstream-audit/Cargo.lock')


def inventory(root=ROOT):
    result = {'schema': 1, 'scope': 'locked candidates; not build or distribution evidence', 'locks': []}
    for name in LOCKS:
        raw = (root / name).read_bytes()
        packages = tomllib.loads(raw.decode())['package']
        rows = []
        for package in packages:
            source = package.get('source')
            if source and source.startswith('registry+') and not package.get('checksum'):
                raise ValueError(f'missing registry checksum: {name}: {package["name"]}')
            rows.append({k: package.get(k) for k in ('name', 'version', 'source', 'checksum')})
        result['locks'].append({'path': name, 'sha256': hashlib.sha256(raw).hexdigest(),
                                'packages': sorted(rows, key=lambda p: (p['name'], p['version']))})
    return result


if __name__ == '__main__':
    print(json.dumps(inventory(), ensure_ascii=False, indent=2))
