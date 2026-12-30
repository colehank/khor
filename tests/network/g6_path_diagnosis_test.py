"""Pure stage/reachability refusal controls; no network activity."""
import json
import unittest
import g6_path_diagnosis as qa


def wire(caller=0,server=1):
    def paths(target):return [[0,1,1,10,10,0,1000,1000],[4,0,0,0,0,0,0,0],[6,target,0,target*3,target*13,0,200000,200000]]
    rows=[('G6_DUAL_TRACE',dict(phase=8,event=3,at_us=1000,request_calls=3,application_received=3,paths=paths(caller))),
        ('G6_DUAL_TRACE',dict(phase=8,event=4,at_us=5000000,request_calls=3,application_received=3,paths=paths(caller))),
        ('G6_DUAL_SERVER',dict(event=2,at_us=900,application_received=3,paths=paths(server))),
        ('G6_DUAL_FAILURE',dict(phase=8,part=2,elapsed=1))]
    return b'\n'.join(marker.encode()+b'='+json.dumps(value).encode() for marker,value in rows)


class PathDiagnosis(unittest.TestCase):
    def test_real_reply_and_selection_wait_are_not_a_business_timeout_or_full_unreachability(self):
        value=qa.diagnosis(wire(),'steady-monitor-v4-v6',101)
        self.assertEqual(value['original_gate'],'failed');self.assertTrue(value['original_reply_observed']);self.assertTrue(value['original_wait_target_timeout'])
        self.assertEqual(value['target_reachability_evidence'],'server_endpoint_only');self.assertEqual(value['server_final_selection'],'not_observed')
    def test_no_seen_target_is_unknown_not_a_claim_of_network_failure(self):
        self.assertEqual(qa.diagnosis(wire(0,0),'steady-monitor-v4-v6',101)['target_reachability_evidence'],'not_observed')
        self.assertEqual(qa.diagnosis(wire(1,1),'steady-monitor-v4-v6',101)['target_reachability_evidence'],'both_endpoint_native_observations')
    def test_scalar_output_does_not_copy_sensitive_input_fields(self):
        data=wire()+b'\nprivate token URL identity\n'
        self.assertNotIn('private',json.dumps(qa.diagnosis(data,'steady-monitor-v4-v6',101)))
    def test_closed_path_facts_survive_absence_from_live_snapshots_without_claiming_admission(self):
        event=dict(side=0,event='closed',family=6,path_ordinal=0,observed_at_us=1001,udp_rx=3,udp_tx=13,stream_rx=0,stream_tx=0,lost_packets=0,rtt_us=200000,missed=None)
        end=dict(stage='original_operation_finished',complete=True,event_count=1,limit=32)
        data=wire()+b'\nG6_DUAL_PATH_EVENT='+json.dumps(event).encode()+b'\nG6_DUAL_PATH_WINDOW='+json.dumps(end).encode()
        value=qa.diagnosis(data,'steady-monitor-v4-v6',101)
        self.assertTrue(value['target_udp_observed']['caller']);self.assertEqual(value['native_event_observation']['caller_target_closed'],1)
        self.assertEqual(value['original_gate'],'failed');self.assertIn('do_not_prove',value['limits'])
        with self.assertRaises(Exception):qa.diagnosis(data.replace(b'"event_count": 1',b'"event_count": 2'),'steady-monitor-v4-v6',101)

    def test_no_fake_pass_without_original_strict_native_proof(self):
        with self.assertRaises(Exception):qa.diagnosis(wire(),'steady-monitor-v4-v6',0)
        for data in (b'',b'x'*(qa.LIMIT+1),wire().replace(b'"event": 3',b'"event": true')):
            with self.assertRaises(Exception):qa.diagnosis(data,'steady-monitor-v4-v6',101)


if __name__=='__main__':unittest.main()
