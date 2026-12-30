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
            ui_settled_within_window=True,other_draft_retained=True,both_views_observed_output=True,
            receipt_observations=[dict(state='delivered',elapsed_seconds=number)]))
    for op in operations:
        op.update(intent='intent-'+op['request'],request_source='ui_offer_sequence_and_original_intent_bound_record')
        op['receipt_query']=dict(ReceiptOffered=dict(session='synthetic',generation='epoch',request=op['request'],intent=op['intent']))
        op['receipt_envelope']=dict(request=op['request'],intent=op['intent'],receipt=op['receipt'])
    result=dict(schema=2,passed=True,failures=[],normal_window_close=True,desktop_pids=[10,11],original=original,
        cleanup=dict(failures=[],confirmed=1,ended=1),access_revocation='separate_existing_task_results_acceptance_not_covered',
        operations=operations,final_effects=4,node_transitions=[dict(old_pid=1,new_pid=2,original_session=True,new_node_ready=True,before_draft_bytes=[24,24],after_draft_bytes=[24,24],before_command_serials=[2,2],after_command_serials=[3,3])],
        receipt_unknown='not_observed',ui_pending_snapshots=0)
    events=[dict(phase=phase,windows=[dict(window=name,desktop_pid=pid,retired=False,pending=False,sending=False,input_bytes=24,command_serial=2 if phase=='handoff_before_stop' else 3,**original)
        for name,pid in (('wide',10),('narrow',11))]) for phase in ('input_1','input_2','handoff_before_stop','handoff_after_ready','input_3','input_4')]
    return result,events


class Controls(unittest.TestCase):
    def test_ui_offered_record_uses_only_matching_intent_query(self):
        from normal_outcomes import offered_query
        session=dict(id='synthetic',generation='epoch')
        record=dict(generation='epoch',digest='a'*64,state='intent_bound',offered=dict(intent='original-intent',state='unknown'))
        query=offered_query(session,'1','a'*64,record)
        self.assertEqual(query,dict(ReceiptOffered=dict(session='synthetic',generation='epoch',request='1',intent='original-intent')))
    def test_legacy_or_malformed_record_cannot_downgrade(self):
        from normal_outcomes import offered_query
        session=dict(id='synthetic',generation='epoch')
        records=[dict(generation='epoch',digest='a'*64,state='delivered'),
            dict(generation='other',digest='a'*64,state='intent_bound',offered=dict(intent='original',state='delivered')),
            dict(generation='epoch',digest='b'*64,state='intent_bound',offered=dict(intent='original',state='delivered')),
            dict(generation='epoch',digest='a'*64,state='intent_bound',offered=dict(intent='',state='delivered'))]
        for record in records:
            with self.assertRaises((AssertionError,KeyError)):offered_query(session,'1','a'*64,record)
    def test_wrong_reply_intent_or_request_refused(self):
        from normal_outcomes import offered_value
        query=dict(ReceiptOffered=dict(session='s',generation='g',request='1',intent='original'))
        valid=dict(request='1',intent='original',receipt=dict(generation='g',digest='a'*64,state='unknown'))
        self.assertEqual(offered_value(dict(ok=True,value=valid),query,'a'*64)['state'],'unknown')
        for changes in (dict(request='2'),dict(intent='other')):
            with self.assertRaises(AssertionError):offered_value(dict(ok=True,value=dict(valid,**changes)),query,'a'*64)
    def test_receipt_query_never_downgrades_to_legacy(self):
        self.red(lambda r,e:r['operations'][0].update(receipt_query=dict(Receipt={})))
    def test_complete_ordinary_flow_does_not_claim_unknown(self):
        report=verify(*fixture())
        self.assertTrue(report['evidence_verified'])
        self.assertEqual(report['receipt_unknown'],'not_observed')
    def red(self,edit):
        result,events=fixture();edit(result,events)
        with self.assertRaises((AssertionError,KeyError)):verify(result,events)
    def test_replaced_shell_red(self):self.red(lambda r,e:e[-1]['windows'][0].update(shell_pid=99))
    def test_replayed_dispatch_red(self):self.red(lambda r,e:r['operations'][0].update(dispatches=2))
    def test_wrong_receipt_red(self):self.red(lambda r,e:r['operations'][0]['receipt'].update(digest='wrong'))
    def test_delivered_without_effect_red(self):self.red(lambda r,e:r['operations'][0].pop('actual_effect_count'))
    def test_timeout_not_late_success(self):self.red(lambda r,e:r['operations'][0].update(ui_settled_within_window=False))
    def test_forced_close_red(self):self.red(lambda r,e:r.update(normal_window_close=False))
    def test_unknown_flag_not_fabricated(self):self.red(lambda r,e:r.update(receipt_unknown='observed'))
    def test_node_not_changed_red(self):self.red(lambda r,e:r['node_transitions'][0].update(new_pid=1))
    def test_natural_receipt_unknown_retained_after_delivery(self):
        result,events=fixture();op=result['operations'][0]
        op['receipt_observations'].insert(0,dict(state='unknown',elapsed_seconds=.1))
        result.update(receipt_unknown='observed')
        self.assertEqual(verify(result,events)['receipt_unknown'],'observed')
    def test_ui_pending_does_not_become_receipt_unknown(self):
        result,events=fixture();events[0]['windows'][0]['pending']=True;result['ui_pending_snapshots']=1
        report=verify(result,events)
        self.assertEqual(report['receipt_unknown'],'not_observed')
        self.assertEqual(report['ui_pending_snapshots'],1)
    def test_fabricated_pending_count_rejected(self):self.red(lambda r,e:r.update(ui_pending_snapshots=1))
    def test_empty_drafts_cannot_pass(self):self.red(lambda r,e:r['node_transitions'][0].update(before_draft_bytes=[0,0],after_draft_bytes=[0,0]))
    def test_handoff_requires_after_ready_snapshot(self):self.red(lambda r,e:e.__setitem__(slice(None),[v for v in e if v['phase']!='handoff_after_ready']))
    def test_stale_handoff_window_report_rejected(self):self.red(lambda r,e:r['node_transitions'][0].update(after_command_serials=[2,2]))
    def test_old_schema_does_not_claim_new_observations(self):self.red(lambda r,e:r.pop('schema'))
    def test_revocation_scope_not_promoted(self):self.red(lambda r,e:r.update(access_revocation='passed'))


if __name__=='__main__':unittest.main()
