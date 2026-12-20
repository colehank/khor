#!/usr/bin/env python3
"""Different real builds: capability absent uses one legacy write, never fallback."""
import argparse
import hashlib
import json
from pathlib import Path
import sys
sys.dont_write_bytecode = True
from delegation import Lab, BODY


def verify(route, task, legacy, root):
    assert hashlib.sha256(task.read_bytes()).digest() != hashlib.sha256(legacy.read_bytes()).digest()
    results = []
    for authority, executor in ((task, legacy), (legacy, task)):
        lab = Lab(route, authority, root, executor_task=executor)
        try:
            manifest, decision = lab.new('compatible-original')
            assert lab.dispatch(manifest, decision)['applied']
            result = lab.finish(manifest)
            operation = manifest['binding']['operation']
            assert result['receipt']['content_digest'] == hashlib.sha256(BODY).hexdigest()
            assert lab.publisher.posts(operation) == 1 and lab.publisher.body(operation) == BODY
            assert not lab.dispatch(manifest, decision)['applied']
            assert lab.publisher.posts(operation) == 1
            results.append({'authority_current': authority == task, 'executor_current': executor == task, 'posts': 1, 'bytes': len(BODY)})
        finally:
            lab.close()
    print(json.dumps({'distinct_builds': True, 'legacy_json_both_directions': results, 'fixture_only': True}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    for name in ('route', 'task', 'legacy', 'root'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    verify(*(getattr(args, name).resolve() for name in ('route', 'task', 'legacy', 'root')))
