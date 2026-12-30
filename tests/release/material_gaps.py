#!/usr/bin/env python3
"""Offline work queues from captured materials and metadata, never approval."""
import argparse
from collections import Counter, defaultdict
import fnmatch
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import tomllib

ROOT = Path(__file__).resolve().parents[2]
DECLARED_MISSING = 'declared license material missing or outside package; manual collection required'
ACTIONS = {
    'workspace_member': 'review_shared_project_materials_and_each_member_applicability',
    'third_party_vendored': 'collect_registered_upstream_and_local_patch_materials',
    'registry': 'inspect_exact_locked_archive_including_nested_notices',
    'git': 'inspect_exact_locked_revision_including_resources',
    'local_path_unresolved': 'establish_local_origin_before_collecting_materials',
    'unresolved': 'resolve_captured_identity_before_collecting_materials',
}


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def fingerprint(value):
    return None if value is None else 'sha256:' + sha(value.encode())


def safe_path(root, relative):
    name = PurePosixPath(relative)
    if name.is_absolute() or '..' in name.parts or str(name) != relative:
        raise ValueError('unsafe_source_reference')
    path = root
    for part in name.parts:
        path = path / part
        if path.is_symlink():
            raise ValueError('source_symlink_refused')
    return path


def relative_manifest(package, metadata):
    # Captured build paths are strings only. Never resolve/open them locally.
    raw, anchor = package.get('manifest_path', ''), metadata.get('workspace_root', '')
    if not raw.startswith('/') or not anchor.startswith('/') or '\\' in raw or '\\' in anchor:
        return None
    path, root = PurePosixPath(raw), PurePosixPath(anchor)
    if '..' in path.parts or '..' in root.parts:
        return None
    try:
        return str(path.relative_to(root))
    except ValueError:
        return None


def declared_member(relative, workspace):
    parts = PurePosixPath(relative).parent.parts
    def matches(pattern):
        target = PurePosixPath(pattern).parts
        return len(target) == len(parts) and all(fnmatch.fnmatchcase(a, b) for a, b in zip(parts, target))
    return any(matches(p) for p in workspace.get('members', [])) and not any(matches(p) for p in workspace.get('exclude', []))


def source_manifest(root, relative, workspace, package):
    try:
        raw = safe_path(root, relative).read_bytes()
        doc = tomllib.loads(raw.decode())['package']
        version = doc['version']
        if version == {'workspace': True}:
            version = workspace['package']['version']
        if doc['name'] != package['name'] or version != package['version']:
            return None
        return sha(raw)
    except (OSError, ValueError, KeyError):
        return None


def report(inventory_raw, metadata_raw, root=ROOT):
    inventory, metadata = json.loads(inventory_raw), json.loads(metadata_raw)
    if inventory.get('schema') != 1 or inventory.get('evidence', {}).get('metadata_sha256') != sha(metadata_raw):
        raise ValueError('captured_metadata_hash_mismatch')
    root = root.resolve()
    root_raw = safe_path(root, 'Cargo.toml').read_bytes()
    workspace = tomllib.loads(root_raw.decode()).get('workspace', {})
    lock_raw = safe_path(root, 'Cargo.lock').read_bytes()
    locked = {(p['name'], p['version'], fingerprint(p.get('source'))) for p in tomllib.loads(lock_raw.decode())['package']}
    review_index = 'docs/architecture/evidence/vendor-reviews.json'
    reviews = {}
    index_path = safe_path(root, review_index)
    if index_path.is_file():
        for relative in json.loads(index_path.read_text())['reviews']:
            raw = safe_path(root, relative).read_bytes()
            row = json.loads(raw)
            reviews[row['path'] + '/Cargo.toml'] = (row, relative, sha(raw))
    members = set(metadata['workspace_members'])
    captured = defaultdict(list)
    for p in metadata['packages']:
        captured[(p['name'], p['version'], fingerprint(p.get('source')))].append(p)
    gaps, local_third_party = [], []
    source_counts, missing_counts = Counter(), Counter()
    groups = defaultdict(list)
    for position, row in enumerate(inventory['packages']):
        name, version = row['name'], row['version']
        if not re.fullmatch('[A-Za-z0-9_-]{1,128}', name) or not re.fullmatch('[A-Za-z0-9.+_-]{1,128}', version):
            raise ValueError('unsafe_package_label')
        if row.get('status') != 'unreviewed':
            raise ValueError('unexpected_review_status')
        key = (name, version, row.get('source'))
        candidates = captured.get(key, [])
        category, proof = 'unresolved', dict(identity='missing_or_ambiguous')
        if len(candidates) == 1:
            package = candidates[0]
            raw_source = package.get('source')
            relative = relative_manifest(package, metadata)
            if raw_source is not None:
                if key in locked and raw_source.startswith(('registry+', 'git+')):
                    category = 'registry' if raw_source.startswith('registry+') else 'git'
                    proof = dict(identity='metadata_and_source_lock', source_fingerprint=fingerprint(raw_source))
            else:
                category = 'local_path_unresolved'
                proof = dict(identity='captured_path_without_origin_proof')
                digest = source_manifest(root, relative, workspace, package) if relative else None
                if digest and package['id'] in members and declared_member(relative, workspace):
                    category = 'workspace_member'
                    proof = dict(identity='captured_workspace_id_and_source_manifest', source_manifest=relative, manifest_sha256=digest)
                elif digest and package['id'] not in members and relative in reviews:
                    review, path, review_sha = reviews[relative]
                    if review['name'] == name and review['version'] == version:
                        category = 'third_party_vendored'
                        proof = dict(identity='captured_path_and_registered_review', source_manifest=relative,
                            manifest_sha256=digest, vendor_review=path, review_sha256=review_sha)
        source_counts[category] += 1
        if category == 'third_party_vendored':
            local_third_party.append(dict(name=name, version=version, status='unreviewed', evidence=proof,
                collected_root_materials=len(row.get('materials', []))))
        missing = []
        if not row.get('materials'):
            missing.append('package_root_material_not_collected')
        if DECLARED_MISSING in row.get('unresolved', []):
            missing.append('declared_material_unavailable_or_outside_package')
        if missing:
            action = ACTIONS[category]
            missing_counts[category] += 1
            group = dict(name=name, version=version, inventory_row=position, status='unreviewed',
                source_class=category, evidence=proof, missing=missing,
                declaration_recorded=bool(row.get('license_declaration')),
                notice_review='not_supplied_not_a_notice_requirement_verdict',
                other_evidence='native_links_resources_modifications_not_assessed', action=action)
            gaps.append(group)
            groups[action].append(position)
    return dict(schema=1, scope='offline material work queues; not SBOM or approval', status='unreviewed',
        inventory_sha256=sha(inventory_raw), metadata_sha256=sha(metadata_raw),
        source_manifest_sha256=sha(root_raw), source_lock_sha256=sha(lock_raw),
        packages=len(inventory['packages']), source_classes=dict(sorted(source_counts.items())),
        missing_packages=len(gaps), missing_source_classes=dict(sorted(missing_counts.items())),
        action_groups=[dict(action=k, count=len(v), inventory_rows=v) for k, v in sorted(groups.items())],
        local_third_party=local_third_party, gaps=gaps,
        limitations=['captured_metadata_hash_binds_inputs_not_build_authenticity',
            'root_material_absence_is_not_a_legal_notice_verdict',
            'source_classes_do_not_assign_license_or_approve_distribution'])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--inventory', type=Path, required=True)
    parser.add_argument('--metadata', type=Path, required=True)
    parser.add_argument('--source-root', type=Path, default=ROOT)
    args = parser.parse_args()
    try:
        result = report(args.inventory.read_bytes(), args.metadata.read_bytes(), args.source_root)
    except (OSError, ValueError, KeyError, TypeError):
        parser.exit(1, 'material_gap_input_rejected\n')
    print(json.dumps(result, ensure_ascii=False, indent=2))
