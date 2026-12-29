"""Light controls: owned local pipes, no product or network process."""
import json
import os
from pathlib import Path
import sys
import unittest
from pool_observation import PoolObservation,validate_pty_evidence,selected_pool_source
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'peer-relay'))
from local_trace import LocalTrace


def failure(**changes):
    row=dict(kind='deadline',stage='read_unacknowledged',probe='unavailable',probe_observations=1,
             path_report='not_attempted',redialed=False,error_class='private text not exported')
    row.update(changes)
    return {'business_recovery_failure':row}


class ObservationControls(unittest.TestCase):
    def test_real_fragmented_pipe_preserves_order_and_separates_cleanup(self):
        observation=PoolObservation();read,write=os.pipe();stream=os.fdopen(read,'rb',buffering=0)
        trace=LocalTrace(stream,observer=observation.observer('controller'))
        try:
            observation.mark('selected_read_begin')
            raw=json.dumps(failure()).encode()+b'\n'
            os.write(write,raw[:17]);os.write(write,raw[17:]);trace.wait(b'private text not exported',1)
            observation.mark('first_failure');observation.mark('cleanup_begin')
            second=json.dumps({'native_path_guard':{'accepted':False,'reason':'expired'}}).encode()+b'\n'
            os.write(write,second);trace.wait(b'expired',1)
        finally:os.close(write);saved=trace.finish();stream.close()
        observation.mark('cleanup_end');result=observation.snapshot();rows=result['events']
        self.assertEqual([row['event'] for row in rows],['selected_read_begin','business_recovery_failure','first_failure','cleanup_begin','native_path_guard','cleanup_end'])
        self.assertFalse(rows[1]['after_failure']);self.assertFalse(rows[1]['during_cleanup'])
        self.assertTrue(rows[4]['after_failure']);self.assertTrue(rows[4]['during_cleanup'])
        self.assertEqual(rows[1]['stderr_offset'],0);self.assertEqual(rows[4]['stderr_offset'],len(raw))
        self.assertEqual(saved,raw+second);self.assertNotIn('private text',json.dumps(result))
        self.assertEqual([r['at_ms'] for r in rows],sorted(r['at_ms'] for r in rows))
        self.assertFalse(result['invalid'] or result['overflow'])

    def test_unknown_or_sensitive_values_fail_closed_without_export(self):
        for change in ({'stage':'secret'},{'kind':'secret'},{'probe':'secret'},
                       {'path_report':'secret'},{'probe_observations':True},
                       {'probe_observations':4},{'redialed':True}):
            observation=PoolObservation();observation.observer('target')(failure(**change),0)
            self.assertTrue(observation.snapshot()['invalid']);self.assertEqual(observation.snapshot()['events'],[])
        observation=PoolObservation();observe=observation.observer('target')
        observe({'native_path_guard':{'accepted':False,'reason':'private arbitrary reason'}},0)
        self.assertTrue(observation.snapshot()['invalid']);self.assertNotIn('private',json.dumps(observation.snapshot()))
        observe({'unknown':{'body':'private'}},0);observe('private',0)
        self.assertEqual(observation.snapshot()['events'],[])

    def test_bounds_and_cross_role_order(self):
        observation=PoolObservation()
        for i in range(129):observation.observer('target' if i%2 else 'controller')(failure(),i)
        value=observation.snapshot();self.assertEqual(len(value['events']),128);self.assertTrue(value['overflow'])
        self.assertFalse(value['invalid']);self.assertEqual(value['limit'],128)
        self.assertEqual(value['clock'],'local_monotonic_stderr_ingestion')
        for bad in (-1,True,128*1024+1):
            observation=PoolObservation();observation.observer('target')(failure(),bad)
            self.assertTrue(observation.snapshot()['invalid'])

    def test_real_success_is_not_inferred_from_prepare_or_guard(self):
        observation=PoolObservation();observe=observation.observer('controller')
        observe({'business_recovery':{'path_report':'accepted','connection_preserved':True,'body':'private'}},0)
        value=observation.snapshot();self.assertEqual(value['events'][0]['path_report'],'accepted')
        self.assertNotIn('passed',value);self.assertNotIn('private',json.dumps(value))
        # Existing business assertions still decide pass/fail; observation has no success override.

    def test_pty_pass_requires_actual_complete_fixed_business_evidence(self):
        value=dict(input_submissions=1,exact_effect_count=1,original_receipt_delivered=True,
                   original_receipt_after_fault=True,original_shell_binding=True,
                   original_generation_digest=True,read_after_fault=True,revoke_read_denied=True,revoke_input_denied=True)
        self.assertEqual(validate_pty_evidence(value),value)
        for key in value:
            bad=dict(value);bad[key]=False if type(value[key]) is bool else 0
            with self.subTest(key=key),self.assertRaises(AssertionError):validate_pty_evidence(bad)
            bad=dict(value);del bad[key]
            with self.assertRaises(AssertionError):validate_pty_evidence(bad)
        for key in ('input_submissions','exact_effect_count'):
            for bad_count in (True,2,None):
                bad=dict(value);bad[key]=bad_count
                with self.assertRaises(AssertionError):validate_pty_evidence(bad)
        bad=dict(value,private_body='not exported')
        with self.assertRaises(AssertionError):validate_pty_evidence(bad)


    def test_selected_source_is_actual_approved_and_within_frozen_two_three_four_pool(self):
        def reply(index):return {'ok':True,'_network':{'udp_bound':True,'mode':'native_auto_relay_pool','after':{'paths':[
            dict(selected=True,kind='relay',on_configured_relay=True,configured_relay_index=index)]}}}
        for sources in (2,3,4):
            for index in range(sources):self.assertEqual(selected_pool_source(reply(index),sources),index)
            for index in (-1,sources,True,None):
                with self.assertRaises(AssertionError):selected_pool_source(reply(index),sources)
        for sources in (1,5,True):
            with self.assertRaises(AssertionError):selected_pool_source(reply(0),sources)
        for kind in ('foreign','isolated','not_relay','duplicate','failed'):
            value=reply(0)
            if kind=='foreign':value['_network']['after']['paths'].append(dict(selected=False,kind='relay',on_configured_relay=False))
            elif kind=='isolated':value['_network']['after']['isolated']=True
            elif kind=='not_relay':value['_network']['after']['paths'][0]['kind']='ip'
            elif kind=='duplicate':value['_network']['after']['paths']*=2
            else:value['ok']=False
            with self.subTest(kind=kind),self.assertRaises(AssertionError):selected_pool_source(value,3)


    def test_optional_pool_route_export_has_no_identity_and_off_rejects_emission(self):
        row=dict(event='connection',at_ms=1,slot=0,side='server',protocol='terminal',closed=False,overflow=False,
                 paths=[dict(kind='relay',source=2,local_source=2,selected=True,stream_tx=3,stream_rx=4,udp_rx=5)])
        enabled=PoolObservation(True);enabled.observer('target')({'pool_route':row},0)
        self.assertEqual(enabled.snapshot()['events'][0]['route'],row);self.assertFalse(enabled.snapshot()['invalid'])
        disabled=PoolObservation();disabled.observer('target')({'pool_route':row},0)
        self.assertTrue(disabled.snapshot()['invalid']);self.assertEqual(disabled.snapshot()['events'],[])
        for field,value in (('url','private'),('slot',True),('side','private')):
            bad=dict(row);bad[field]=value;seen=PoolObservation(True);seen.observer('target')({'pool_route':bad},0)
            self.assertTrue(seen.snapshot()['invalid']);self.assertNotIn('private',json.dumps(seen.snapshot()))
        row['checkpoint']=True;enabled.observer('target')({'pool_route':row},1)
        self.assertFalse(enabled.snapshot()['invalid'])
        enabled.observer('target')({'pool_route':dict(event='limit',at_ms=2)},1)
        self.assertTrue(enabled.snapshot()['route_limited'])



if __name__=='__main__':unittest.main()
