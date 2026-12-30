"""Synthetic offline controls; no process, window, network, clock sleep or signal."""
import copy
import hashlib
import unittest
from check_normal_outcomes import verify
from normal_outcomes import line


def fixture():
    original=dict(session='synthetic',generation='epoch',host_pid=3,shell_pid=4)
    operations=[]
    for number in range(1,5):
        digest=hashlib.sha256((line(number)+'\n').encode()).hexdigest()
        operations.append(dict(number=number,window='wide' if number%2 else 'narrow',request=str(number),dispatches=1,
            expected_digest=digest,receipt=dict(generation='epoch',digest=digest,state='delivered'),actual_effect_count=number,
            confirmed_in_observation_window=True,other_draft_retained=True,both_views_observed_output=True,
            receipt_unknown_observed=False,pending_after_send_observed=False,receipt_observations=[dict(state='delivered',elapsed_seconds=number)]))
    result=dict(passed=True,failures=[],normal_window_close=True,desktop_pids=[10,11],original=original,
        cleanup=dict(failures=[],confirmed=1,ended=1),access_revocation='separate_existing_task_results_acceptance_not_covered',
        operations=operations,final_effects=4,node_transitions=[dict(old_pid=1,new_pid=2,original_session=True,drafts_retained=True)],
        unknown_observed=False,unknown_coverage='not_observed')
    events=[dict(phase=phase,windows=[dict(window=name,desktop_pid=pid,retired=False,pending=False,sending=False,**original)
        for name,pid in (('wide',10),('narrow',11))]) for phase in ('input_1','input_2','normal_node_handoff','input_3','input_4')]
    return result,events


class Controls(unittest.TestCase):
    def test_complete_ordinary_flow_does_not_claim_unknown(self):
        report=verify(*fixture())
        self.assertTrue(report['evidence_verified'])
        self.assertEqual(report['unknown_coverage'],'not_observed')
    def red(self,edit):
        result,events=fixture();edit(result,events)
        with self.assertRaises((AssertionError,KeyError)):verify(result,events)
    def test_replaced_shell_red(self):self.red(lambda r,e:e[-1]['windows'][0].update(shell_pid=99))
    def test_replayed_dispatch_red(self):self.red(lambda r,e:r['operations'][0].update(dispatches=2))
    def test_wrong_receipt_red(self):self.red(lambda r,e:r['operations'][0]['receipt'].update(digest='wrong'))
    def test_delivered_without_effect_red(self):self.red(lambda r,e:r['operations'][0].pop('actual_effect_count'))
    def test_timeout_not_late_success(self):self.red(lambda r,e:r['operations'][0].update(confirmed_in_observation_window=False))
    def test_forced_close_red(self):self.red(lambda r,e:r.update(normal_window_close=False))
    def test_unknown_flag_not_fabricated(self):self.red(lambda r,e:r.update(unknown_observed=True))
    def test_node_not_changed_red(self):self.red(lambda r,e:r['node_transitions'][0].update(new_pid=1))
    def test_natural_receipt_unknown_retained_after_delivery(self):
        result,events=fixture();op=result['operations'][0]
        op['receipt_observations'].insert(0,dict(state='unknown',elapsed_seconds=.1));op['receipt_unknown_observed']=True
        result.update(unknown_observed=True,unknown_coverage='natural_observation_only_not_forced')
        self.assertEqual(verify(result,events)['unknown_coverage'],'natural_observation_only_not_forced')
    def test_pending_flag_requires_window_observation(self):self.red(lambda r,e:r['operations'][0].update(pending_after_send_observed=True))
    def test_revocation_scope_not_promoted(self):self.red(lambda r,e:r.update(access_revocation='passed'))


if __name__=='__main__':unittest.main()
