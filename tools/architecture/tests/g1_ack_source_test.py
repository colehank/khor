"""Offline exact-source and reversible-layer controls; never runs Cargo or network."""
from copy import deepcopy
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from network_common_layers import reviewed

ROOT=Path(__file__).resolve().parents[3]
spec=importlib.util.spec_from_file_location('vendor_policy',ROOT/'tools/architecture/vendor_policy.py')
policy=importlib.util.module_from_spec(spec);spec.loader.exec_module(policy)
PROOF=json.loads((ROOT/'docs/architecture/evidence/g1-ack38/provenance.json').read_text())
ROW=next(row for row in policy.REVIEWS if row['name']=='noq-proto')
SCOPE={'src/connection/mod.rs','src/connection/paths.rs','src/connection/stats.rs','src/lib.rs',
       'src/tests/mod.rs','src/connection/ack_source_contract.rs','src/tests/ack_source.rs'}


def _layers(proof,row):
    policy.require(row['patches']==[proof['prior_patch'],proof['patch']], 'ACK source layer order changed')
    for path,expected in ((proof['prior_patch'],proof['prior_patch_sha256']),
                          (proof['patch'],proof['patch_sha256'])):
        policy.require(hashlib.sha256(policy.local(path).read_bytes()).hexdigest()==expected,'ACK source patch hash changed')
    policy.require((row['version'],row['source'],row['checksum'])==
        (proof['version'],proof['source'],proof['registry_checksum']),'ACK source registry baseline changed')
    changed={name for name in set(proof['baseline_files'])|set(row['files'])
             if proof['baseline_files'].get(name)!=row['files'].get(name)}
    policy.require(changed==SCOPE,'ACK source escaped reviewed local metadata/test scope')


def layers(proof=PROOF,row=ROW):
    with reviewed(policy,row,proof['patch']) as (prepared,_):_layers(proof,prepared)


class SourceControls(unittest.TestCase):
    def test_exact_layers_and_existing_registry_reconstruction(self):
        layers();policy.check_sources(ROW);policy.reconstruct_upstream(ROW);policy.check_audit()
    def test_ack_layer_alone_reverses_to_exact_prior_770_tree_and_reapplies(self):
        with reviewed(policy,ROW,PROOF['patch']) as (prepared,copy):
            patch=policy.local(PROOF['patch'])
            for reverse,expected in ((True,PROOF['baseline_files']),(False,prepared['files'])):
                options=['--reverse'] if reverse else []
                subprocess.run(['git','apply','--unidiff-zero','--check',*options,str(patch)],cwd=copy,check=True,capture_output=True)
                subprocess.run(['git','apply','--unidiff-zero',*options,str(patch)],cwd=copy,check=True,capture_output=True)
                self.assertEqual(policy.file_hashes(copy),expected)
    def test_patch_order_hash_registry_and_extra_scope_are_rejected(self):
        changed=deepcopy(ROW);changed['patches'].reverse()
        with self.assertRaises(ValueError):layers(row=changed)
        changed=deepcopy(PROOF);changed['prior_patch_sha256']='0'*64
        with self.assertRaises(ValueError):layers(proof=changed)
        changed=deepcopy(PROOF);changed['patch_sha256']='0'*64
        with self.assertRaises(ValueError):layers(proof=changed)
        changed=deepcopy(ROW);changed['checksum']='0'*64
        with self.assertRaises(ValueError):layers(row=changed)
        changed=deepcopy(ROW);changed['files']['src/crypto.rs']='0'*64
        with self.assertRaises(ValueError):layers(row=changed)
        changed=deepcopy(ROW['files']);changed['src/connection/stats.rs']='0'*64
        with self.assertRaises(ValueError):policy.check_sources(ROW,changed)

if __name__=='__main__':unittest.main()
