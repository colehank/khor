"""Reviewed original native readiness/pruning; unchanged idle/probe/ACK limits."""
from copy import deepcopy
import json
import hashlib
from pathlib import Path
import unittest
from network_common_layers import reviewed, apply, locks, SCOPES
from g1_ack_observation_test import policy
ROOT=Path(__file__).resolve().parents[3]
PROOF=json.loads((ROOT/'docs/architecture/evidence/g6-prune45/provenance.json').read_text())

def function(source,name):
    begin=source.index('fn '+name+'(');opening=source.index('{',begin);depth=1;end=opening+1
    while depth:
        depth+=(source[end]=='{')-(source[end]=='}');end+=1
    return source[begin:end]

def verify(layer,row):
    policy.require(row['patches']==[p['path'] for p in layer['prior_patches']]+[layer['patch']], 'G6 source prefix/order changed')
    policy.require({k:row[k] for k in layer['baseline_policy']}==layer['baseline_policy'], 'G6 registry/roles/audit changed')
    policy.require(row['files']==layer['after_files'], 'G6 complete source map differs')
    for item in layer['prior_patches']+[dict(path=layer['patch'],sha256=layer['patch_sha256'])]:
        policy.require(hashlib.sha256(policy.local(item['path']).read_bytes()).hexdigest()==item['sha256'], 'G6 source patch changed')
    changed={p for p in set(layer['baseline_files'])|set(row['files']) if layer['baseline_files'].get(p)!=row['files'].get(p)}
    policy.require(changed==SCOPES[('g6-prune45',row['name'])], 'G6 source escaped exact reviewed scope')

class G6ReadySources(unittest.TestCase):
    def test_exact_full_inverse_replay_and_original_native_ack_idle_probe_guards(self):
        unchanged={
            'iroh':{'src/socket/remote_map/remote_state.rs':['probe_recovery_paths','begin_path_preparation','finish_path_preparation']},
            'noq-proto':{'src/connection/mod.rs':['inner_on_ack_received','on_packet_acked','close_path_inner','set_path_status','set_path_max_idle_timeout']},
        }
        for layer in PROOF['layers']:
            row=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            with reviewed(policy,row,layer['patch']) as (prepared,copy):
                verify(layer,prepared)
                self.assertEqual(prepared['files'],layer['after_files'])
                after={path:(copy/path).read_text() for path in unchanged.get(row['name'],{})}
                apply(policy,copy,layer['patch'],True)
                self.assertEqual(policy.file_hashes(copy),layer['baseline_files'])
                for path,names in unchanged.get(row['name'],{}).items():
                    before=(copy/path).read_text()
                    for name in names:self.assertEqual(function(before,name),function(after[path],name))
                apply(policy,copy,layer['patch'])
                self.assertEqual(policy.file_hashes(copy),layer['after_files'])
            policy.reconstruct_upstream(row)
        locks(policy,PROOF)

    def test_missing_or_reordered_source_tail_and_changed_policy_fail_closed(self):
        for layer in PROOF['layers']:
            current=next(row for row in policy.REVIEWS if row['name']==layer['name'])
            for kind in ('unknown','order','policy'):
                row=deepcopy(current)
                if kind=='unknown':row['patches'].append('unknown.patch')
                elif kind=='order':row['patches'].reverse()
                else:row['allowed_workspace_roots'].append('unreviewed-role')
                with self.subTest(crate=layer['name'],kind=kind),self.assertRaises(ValueError):
                    with reviewed(policy,row,layer['patch']) as (prepared,_):verify(layer,prepared)

    def test_original_connection_and_one_ready_backup_do_not_add_timer_or_io(self):
        source=(ROOT/'vendor/iroh/src/socket/remote_map/remote_state.rs').read_text()
        recovery=function(source,'current_recovery_preference')
        self.assertIn('r.generation == connection.recovery_generation',recovery)
        self.assertIn('Instant::now() < r.expires',recovery)
        self.assertIn('Some(&recovery.original)',recovery)
        self.assertNotIn('expires =',recovery)
        pruning=function(source,'apply_selected_path')
        self.assertIn('.min_by_key(',pruning)
        self.assertIn('retained_backup == Some((*path_id, generation))',pruning)
        self.assertIn('path.close_if_generation(generation)',pruning)
        native=(ROOT/'vendor/noq-proto/src/connection/mod.rs').read_text()
        ready=function(native,'path_readiness')
        for guard in ('self.is_closed()','path.validated','!path.draining','!self.abandoned_paths.contains','self.remote_cids.contains_key'):
            self.assertIn(guard,ready)
        self.assertNotIn('for ',ready)
        for name in ('close_path_if_generation','set_path_status_if_generation'):
            guarded=function(native,name)
            self.assertIn('current != generation',guarded)
            self.assertIn('self.abandoned_paths.contains',guarded)

if __name__=='__main__':unittest.main()
