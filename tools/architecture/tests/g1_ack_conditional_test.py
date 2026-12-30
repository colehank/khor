"""Exact ordered conditional-switch layers, including the published Noq wrapper."""
from network_common_layers import locks, reviewed
from copy import deepcopy
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
import unittest
ROOT=Path(__file__).resolve().parents[3]
spec=importlib.util.spec_from_file_location('observer_source',ROOT/'tools/architecture/tests/g1_ack_observation_test.py')
base=importlib.util.module_from_spec(spec);spec.loader.exec_module(base)
PROOF=json.loads((ROOT/'docs/architecture/evidence/g1-conditional38/provenance.json').read_text())
SCOPE={
 'noq-proto':{'src/connection/mod.rs','src/connection/path_move.rs','src/connection/path_move_contract.rs','src/lib.rs','src/tests/mod.rs','src/tests/path_move.rs'},
 'iroh':{'src/socket/ack_observation.rs','src/socket/ack_optimization.rs','src/socket/remote_map/remote_state.rs'},
 'noq':{'src/connection.rs','src/lib.rs'},
}
def verify(layer,row):
    expected=[entry['path'] for entry in layer['prior_patches']]+[layer['patch']]
    base.policy.require(row['patches']==expected,'unknown/reordered conditional layer')
    for entry in layer['prior_patches']+[dict(path=layer['patch'],sha256=layer['patch_sha256'])]:
        base.policy.require(hashlib.sha256(base.policy.local(entry['path']).read_bytes()).hexdigest()==entry['sha256'],'conditional prior/new patch bytes changed')
    base.policy.require({key:row[key] for key in layer['baseline_policy']}==layer['baseline_policy'],'conditional registry/license/roles/audit changed')
    base.policy.require(row['files']==layer['after_files'],'conditional source map differs')
    changed={name for name in set(layer['baseline_files'])|set(row['files']) if layer['baseline_files'].get(name)!=row['files'].get(name)}
    base.policy.require(changed==SCOPE[row['name']],'conditional scope changed')
class ConditionalSources(unittest.TestCase):
    def test_all_exact_sources_and_complete_original_registry_chain(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            with reviewed(base.policy,row,layer['patch']) as (prepared,_):verify(layer,prepared)
            base.policy.reconstruct_upstream(row)
        base.policy.check_audit()
        locks(base.policy,PROOF)
    def test_each_layer_peels_to_its_exact_full_baseline_then_replays(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            with reviewed(base.policy,row,layer['patch']) as (prepared,copy):
                base.apply(copy,layer['patch'],True);self.assertEqual(base.policy.file_hashes(copy),layer['baseline_files'])
                base.apply(copy,layer['patch']);self.assertEqual(base.policy.file_hashes(copy),prepared['files'])
    def test_unknown_duplicate_reordered_metadata_scope_and_patch_changes_reject(self):
        for layer in PROOF['layers']:
            row=next(row for row in base.policy.REVIEWS if row['name']==layer['name'])
            with reviewed(base.policy,row,layer['patch']) as (prepared,_):row=deepcopy(prepared)
            for tail in ('unknown.patch',layer['patch']):
                wrong=deepcopy(row);wrong['patches'].append(tail)
                with self.assertRaises(ValueError):verify(layer,wrong)
            wrong=deepcopy(row);wrong['patches'].reverse()
            if len(wrong['patches'])>1:
                with self.assertRaises(ValueError):verify(layer,wrong)
            wrong=deepcopy(layer);wrong['patch_sha256']='0'*64
            with self.assertRaises(ValueError):verify(wrong,row)
            wrong=deepcopy(row);wrong['audit_features'].append('unreviewed')
            with self.assertRaises(ValueError):verify(layer,wrong)
            wrong=deepcopy(row);wrong['files']['src/crypto.rs']='0'*64
            with self.assertRaises(ValueError):verify(layer,wrong)

if __name__=='__main__':unittest.main()
