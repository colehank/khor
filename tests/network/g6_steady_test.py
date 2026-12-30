"""Pure strict-carrier/stability refusal controls; no networking or compilation."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import g6_steady as qa


def value(case='steady-monitor-v4-v6'):
    pool=case.startswith('pool-');target=0 if case.endswith('relay') else 6 if case.endswith('v4-v6') else 4
    progress=[0,0,0];progress[{0:0,4:1,6:2}[target]]=1
    original=dict(case=case.replace('steady-','',1),passed=True,same_endpoint_and_connection=True,relay_retained=True,
        application_requests_received=3,fault_dropped_packets=1,after_change_reply_ms=4999,requested_target_family=target,
        target_ip_delivery_proven=target!=0,strict_original_carrier=dict(both_selected_target=True,within_original_five_seconds=True,caller_rx_progress=progress,server_rx_progress=progress))
    if pool:original.update(real_pool_sources=2,request_calls=3,held_dispatches=1,policy_denied_without_dispatch=True,reply_permission_denied_without_delivery=True)
    steady=dict(sample_count=100,elapsed_us=30000000,target_family=target,same_original_connections=True,same_authenticated_peers=True,no_reconnect=True,event_streams_complete=True,path_events_observed=0,old_selections_seen=0,event_limit=256,request_errors=0,
        request_calls_before=3,request_calls_after=103,received_before=4 if pool else 3,received_after=104 if pool else 103,
        held_dispatches_before=2 if pool else 1,held_dispatches_after=2 if pool else 1,
        scope='blocked_old_family_stability_not_interface_epoch_retirement',
        samples=[dict(sequence=i,reply_us=4999999,caller_rx_progress=progress.copy(),server_rx_progress=progress.copy(),both_selected_target=True) for i in range(100)])
    return dict(schema=1,case=case,passed=True,cleanup_confirmed=True,original_switch=original,steady=steady)


def wire(v):return b'G6_DUAL_TRACE_OVERFLOW=0\n'*14+('G6_DUAL_RESULT='+json.dumps(v)+'\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 83 filtered out; finished in 40.00s\n').encode()


class SteadyControls(unittest.TestCase):
    def test_six_independent_groups_require_actual_two_way_carrier_and_hundred_original_requests(self):
        for case in qa.CASES:self.assertEqual(qa.network_result(wire(value(case)),0,case),value(case))
    def test_old_mixed_carrier_success_does_not_prove_stricter_current_group(self):
        v=value();v['original_switch'].update(target_ip_delivery_proven=False,business_carrier='mixed_or_unknown');v['original_switch'].pop('strict_original_carrier')
        with self.assertRaises(Exception):qa.network_result(wire(v),0,v['case'])
    def test_late_original_replay_wrong_origin_or_permission_controls_do_not_pass(self):
        for mutate in (
            lambda v:v['original_switch'].update(after_change_reply_ms=5000),
            lambda v:v['original_switch'].update(fault_dropped_packets=0),
            lambda v:v['original_switch'].update(application_requests_received=4),
            lambda v:v['original_switch'].update(real_pool_sources=1),
            lambda v:v['original_switch'].update(reply_permission_denied_without_delivery=False),
            lambda v:v['steady'].update(received_after=103),
            lambda v:v['steady'].update(held_dispatches_after=3),
        ):
            v=value('pool-steady-monitor-v6-v4');mutate(v)
            with self.assertRaises(Exception):qa.network_result(wire(v),0,v['case'])
    def test_empty_wait_short_run_missing_progress_old_carrier_revival_and_duplicate_payload_fail(self):
        for mutate in (
            lambda s:s.update(elapsed_us=29999999),lambda s:s.update(sample_count=0),
            lambda s:s.update(event_streams_complete=False),lambda s:s.update(old_selections_seen=1),lambda s:s.update(path_events_observed=257),
            lambda s:s.update(no_reconnect=False),lambda s:s.update(same_original_connections=False),
            lambda s:s['samples'][50].update(reply_us=5000000),lambda s:s['samples'][50].update(sequence=49),
            lambda s:s['samples'][50].update(both_selected_target=False),
            lambda s:s['samples'][50].update(caller_rx_progress=[0,0,0]),
            lambda s:s['samples'][50].update(server_rx_progress=[1,0,1]),
            lambda s:s.update(scope='retired_interface_epoch_proven'),
        ):
            v=value();mutate(v['steady'])
            with self.assertRaises(Exception):qa.network_result(wire(v),0,v['case'])
    def test_failed_exit_trace_overflow_missing_cleanup_and_duplicate_records_fail(self):
        v=value()
        for output,code in ((wire(v),1),(wire(v).replace(b'TRACE_OVERFLOW=0',b'TRACE_OVERFLOW=1',1),0),(wire(v)+wire(v),0),(b'',0)):
            with self.assertRaises(Exception):qa.network_result(output,code,v['case'])
        v['cleanup_confirmed']=False
        with self.assertRaises(Exception):qa.network_result(wire(v),0,v['case'])
    def test_unapproved_child_has_no_mutation_or_configuration_authority(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'never-created'
            result=subprocess.run([sys.executable,'-BS',qa.__file__,'--namespace-child','--case',qa.CASES[0],
                '--network-test-bin','private-not-executed','--gate','private-not-executed','--root',str(root)],capture_output=True,text=True,timeout=3)
            self.assertNotEqual(result.returncode,0);self.assertFalse(root.exists());self.assertEqual(result.stdout,'');self.assertNotIn('private-not-executed',result.stderr)


if __name__=='__main__':unittest.main()
