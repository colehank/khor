"""Strict standalone source proof for the two opt-in ACK observation layers."""
from copy import deepcopy
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from network_common_layers import reviewed, locks
ROOT=Path(__file__).resolve().parents[3]
spec=importlib.util.spec_from_file_location('vendor_policy',ROOT/'tools/architecture/vendor_policy.py')
policy=importlib.util.module_from_spec(spec);spec.loader.exec_module(policy)
PROOF=json.loads((ROOT/'docs/architecture/evidence/g1-observation38/provenance.json').read_text())
SCOPE={
 'noq-proto':{'src/config/transport.rs','src/connection/ack_observer.rs','src/connection/mod.rs','src/connection/stats.rs','src/lib.rs'},
 'iroh':{'src/endpoint.rs','src/endpoint/quic.rs','src/socket.rs','src/socket/ack_observation.rs','src/socket/remote_map/remote_state.rs'},
}


def verify(layer,row):
    expected=[entry['path'] for entry in layer['prior_patches']]+[layer['patch']]
    policy.require(row['patches']==expected,'unknown or reordered observer patch layer')
    for entry in layer['prior_patches']+[dict(path=layer['patch'],sha256=layer['patch_sha256'])]:
        policy.require(hashlib.sha256(policy.local(entry['path']).read_bytes()).hexdigest()==entry['sha256'],'observer layer patch bytes changed')
    policy.require({key:row[key] for key in layer['baseline_policy']}==layer['baseline_policy'],'observer layer changed registry/audit/roles/license')
    policy.require(row['files']==layer['after_files'],'observer source map differs from independent proof')
    changed={name for name in set(layer['baseline_files'])|set(row['files']) if layer['baseline_files'].get(name)!=row['files'].get(name)}
    policy.require(changed==SCOPE[row['name']],'observer escaped reviewed metadata/setup/actor scope')


def apply(directory,patch,reverse=False):
    options=['--reverse'] if reverse else []
    for check in (['--check'],[]):
        subprocess.run(['git','apply','--unidiff-zero',*check,*options,str(policy.local(patch))],cwd=directory,check=True,capture_output=True)


class ObserverSources(unittest.TestCase):
    def test_exact_source_policy_and_registry_reconstruction(self):
        for layer in PROOF['layers']:
            row=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            with reviewed(policy,row,layer['patch']) as (prepared,_):verify(layer,prepared)
            policy.reconstruct_upstream(row)
        policy.check_audit()
        locks(policy,PROOF)
    def test_each_new_layer_peels_to_its_exact_independent_baseline_and_reapplies(self):
        for layer in PROOF['layers']:
            row=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            with reviewed(policy,row,layer['patch']) as (prepared,copy):
                apply(copy,layer['patch'],True);self.assertEqual(policy.file_hashes(copy),layer['baseline_files'])
                apply(copy,layer['patch']);self.assertEqual(policy.file_hashes(copy),prepared['files'])
    def test_unknown_tail_changed_prior_patch_scope_or_policy_is_rejected(self):
        for layer in PROOF['layers']:
            row=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            wrong=deepcopy(row);wrong['patches'].append('unreviewed.patch')
            with self.assertRaises(ValueError):verify(layer,wrong)
            wrong=deepcopy(layer);wrong['prior_patches'][0]['sha256']='0'*64
            with self.assertRaises(ValueError):verify(wrong,row)
            wrong=deepcopy(layer);wrong['patch_sha256']='0'*64
            with self.assertRaises(ValueError):verify(wrong,row)
            wrong=deepcopy(row);wrong['audit_features'].append('unreviewed')
            with self.assertRaises(ValueError):verify(layer,wrong)
            wrong=deepcopy(row);wrong['files']['src/crypto.rs']='0'*64
            with self.assertRaises(ValueError):verify(layer,wrong)

if __name__=='__main__':unittest.main()
