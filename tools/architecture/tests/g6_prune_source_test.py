"""Strict native G6 RED prefix, complete inverse/replay, and cold getter scope."""
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import unittest
from network_common_layers import reviewed, locks
from g1_ack_observation_test import policy

ROOT=Path(__file__).resolve().parents[3]
PROOF=json.loads((ROOT/'docs/architecture/evidence/g6-prune45-red/provenance.json').read_text())

class G6PruneSources(unittest.TestCase):
    def test_exact_full_predecessors_and_registry_reconstruction(self):
        for layer in PROOF['layers']:
            row=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            with reviewed(policy,row,layer['patch']) as (prepared,copy):
                self.assertEqual(prepared['files'],layer['after_files'])
                self.assertEqual(policy.file_hashes(copy),layer['after_files'])
                from network_common_layers import apply
                apply(policy,copy,layer['patch'],True)
                self.assertEqual(policy.file_hashes(copy),layer['baseline_files'])
                apply(policy,copy,layer['patch'])
                self.assertEqual(policy.file_hashes(copy),layer['after_files'])
            policy.reconstruct_upstream(row)
        locks(policy,PROOF)

    def test_unknown_tail_or_changed_full_source_map_cannot_pass(self):
        for layer in PROOF['layers']:
            current=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            for kind in ('unknown','files'):
                row=deepcopy(current)
                if kind=='unknown':row['patches'].append('unknown.patch')
                else:row['files']['unreviewed.rs']='0'*64
                with self.subTest(crate=layer['name'],kind=kind),self.assertRaises(ValueError):
                    with reviewed(policy,row,layer['patch']):pass

    def test_red_keeps_original_pruning_decision_and_only_reads_original_counter(self):
        layer=next(layer for layer in PROOF['layers'] if layer['name']=='iroh')
        row=next(row for row in policy.REVIEWS if row['name']=='iroh')
        with reviewed(policy,row,layer['patch']) as (_,copy):
            source=(copy/'src/socket/remote_map/remote_state.rs').read_text()
            self.assertIn('client && candidate.is_ip() && candidate != selected && ip_paths > 1',source)
            self.assertIn('_pending_send: bool',source)
            self.assertIn('_retain_ready_backup: bool',source)
        layer=next(layer for layer in PROOF['layers'] if layer['name']=='noq')
        row=next(row for row in policy.REVIEWS if row['name']=='noq')
        with reviewed(policy,row,layer['patch']) as (_,copy):
            source=(copy/'src/connection.rs').read_text()
            getter=source.split('pub fn pending_send_streams(&self) -> usize {',1)[1].split('\n    }',1)[0]
            self.assertIn('lock_without_waking("pending_send_streams")',getter)
            self.assertIn('state.inner.is_closed()',getter)
            self.assertIn('state.inner.streams().send_streams()',getter)
            self.assertNotIn('wake',getter.replace('lock_without_waking',''))

if __name__=='__main__':unittest.main()
