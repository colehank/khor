"""Strict offline common-layer integration negatives, no Cargo/network execution."""
from copy import deepcopy
import hashlib
import unittest
from unittest.mock import patch
from pathlib import Path
import tempfile
from network_common_layers import reviewed,locks,registry,historical_review
from g1_ack_observation_test import policy,PROOF


class CommonLayerControls(unittest.TestCase):
    def test_approved_zbus_increment_reconstructs_original_lock_without_rewriting_it(self):
        original=policy.local('Cargo.lock').read_bytes()
        locks(policy,PROOF)
        self.assertEqual(policy.local('Cargo.lock').read_bytes(),original)
        forged=deepcopy(PROOF)
        forged['locks']['Cargo.lock']=hashlib.sha256(original).hexdigest()
        with self.assertRaises(ValueError):locks(policy,forged)

    def test_unknown_reordered_tail_and_changed_roles_fail_before_historical_view(self):
        row=next(row for row in policy.REVIEWS if row['name']=='noq-proto')
        target='docs/architecture/evidence/g1-ack38/source.patch'
        for kind in ('unknown','reordered','roles','files'):
            changed=deepcopy(row)
            if kind=='unknown':changed['patches'].append('unregistered.patch')
            if kind=='reordered':changed['patches'].reverse()
            if kind=='roles':changed['allowed_workspace_roots'].append('unreviewed-role')
            if kind=='files':changed['files']['unreviewed.rs']='0'*64
            with self.subTest(kind=kind),self.assertRaises(ValueError):
                with reviewed(policy,changed,target):pass

    def test_historical_ledger_requires_registered_exact_current_predecessor(self):
        snapshot=registry(policy)['review_snapshots'][0]
        historical_review(policy,snapshot['historical_path'],snapshot['sha256'])
        for path,sha in ((snapshot['historical_path'],'0'*64),('unknown.json',snapshot['sha256'])):
            with self.subTest(path=path,sha=sha),self.assertRaises(ValueError):
                historical_review(policy,path,sha)

    def test_conditional_lock_layers_reject_current_lock_tampering(self):
        import json
        proof=json.loads(policy.local('docs/architecture/evidence/g1-conditional38/provenance.json').read_text())
        locks(policy,proof)
        original_local=policy.local
        for name in proof['locks']:
            with self.subTest(lock=name),tempfile.TemporaryDirectory(prefix='khor-lock-negative-') as temporary:
                altered=Path(temporary)/'Cargo.lock'
                altered.write_bytes(original_local(name).read_bytes()+b'\n# unregistered change\n')
                with patch.object(policy,'local',side_effect=lambda path:altered if path==name else original_local(path)):
                    with self.assertRaises(ValueError):locks(policy,proof)

    def test_registry_protects_preexisting_rebuild_and_evidence_bytes(self):
        data=registry(policy)
        self.assertIn('crates/host/src/peer/terminal.rs',data['preserved_files'])
        self.assertIn('crates/network/src/p2p/recovery_tests/dual_pool.rs',data['preserved_files'])
        self.assertIn('docs/architecture/evidence/noq770/vendor.json',data['preserved_files'])
        self.assertIn('tools/architecture/vendor_policy.py',data['preserved_files'])


if __name__=='__main__':unittest.main()
