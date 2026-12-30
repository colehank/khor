"""Strict reversible speed-layer proof. No builds or network operations."""
import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import shutil
import unittest
from copy import deepcopy
from network_common_layers import reviewed, locks, historical_review
ROOT=Path(__file__).resolve().parents[3]
spec=importlib.util.spec_from_file_location('observer_source',ROOT/'tools/architecture/tests/g1_ack_observation_test.py')
base=importlib.util.module_from_spec(spec);spec.loader.exec_module(base)
PROOF=json.loads((ROOT/'docs/architecture/evidence/g1-optimization38/provenance.json').read_text())
SCOPE={'src/endpoint.rs','src/socket.rs','src/socket/ack_observation.rs','src/socket/ack_optimization.rs','src/socket/remote_map/remote_state.rs'}


def verify(layer,row):
    expected=[entry['path'] for entry in layer['prior_patches']]+[layer['patch']]
    base.policy.require(row['patches']==expected,'unknown or reordered optimization patch')
    for entry in layer['prior_patches']+[dict(path=layer['patch'],sha256=layer['patch_sha256'])]:
        base.policy.require(hashlib.sha256(base.policy.local(entry['path']).read_bytes()).hexdigest()==entry['sha256'],'optimization changed prior or new patch bytes')
    base.policy.require({key:row[key] for key in layer['baseline_policy']}==layer['baseline_policy'],'optimization changed infrastructure/roles/audit policy')
    base.policy.require(row['files']==layer['after_files'],'optimization source differs from proof')
    changed={name for name in set(row['files'])|set(layer['baseline_files']) if row['files'].get(name)!=layer['baseline_files'].get(name)}
    base.policy.require(changed==SCOPE,'optimization source scope changed')


class OptimizationSource(unittest.TestCase):
    def test_complete_sources_policy_and_original_registry_reconstruction(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            with reviewed(base.policy,row,layer['patch']) as (prepared,_):verify(layer,prepared)
            base.policy.reconstruct_upstream(row)
        base.policy.check_audit()
        historical_review(base.policy,'docs/architecture/evidence/noq770/vendor.json',PROOF['noq_review_sha256'])
        locks(base.policy,PROOF)
    def test_new_layer_alone_peels_to_exact_reviewed_observation_tree(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            with reviewed(base.policy,row,layer['patch']) as (prepared,copy):
                base.apply(copy,layer['patch'],True);self.assertEqual(base.policy.file_hashes(copy),layer['baseline_files'])
                base.apply(copy,layer['patch']);self.assertEqual(base.policy.file_hashes(copy),prepared['files'])
    def test_unknown_tail_policy_hash_and_source_scope_are_rejected(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            changed=deepcopy(row);changed['patches'].append('unreviewed')
            with self.assertRaises(ValueError):verify(layer,changed)
            changed=deepcopy(layer);changed['prior_patches'][0]['sha256']='0'*64
            with self.assertRaises(ValueError):verify(changed,row)
            changed=deepcopy(row);changed['audit_features'].append('unreviewed')
            with self.assertRaises(ValueError):verify(layer,changed)
            changed=deepcopy(row);changed['files']['src/crypto.rs']='0'*64
            with self.assertRaises(ValueError):verify(layer,changed)

if __name__=='__main__':unittest.main()
