"""Offline refusal controls for the independent real two-origin G6 fixture."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import isolated_prefix as qa

CASES=('pool-monitor-v4-v6','pool-monitor-v6-v4','pool-monitor-relay')

class PoolControls(unittest.TestCase):
    def test_pool_case_cannot_use_single_origin_result(self):
        for case in CASES:
            marker=('G6_DUAL_RESULT='+json.dumps(dict(passed=True,case=case))+'\n1 passed; 0 failed; 0 ignored;').encode()
            with self.assertRaises(qa.IsolationFailure):qa.network_result(marker,0,case)

    def test_complete_pool_marker_and_refusal_controls(self):
        for case in CASES:
            proof=dict(passed=True,case=case,real_pool_sources=2,same_endpoint_and_connection=True,
                relay_retained=True,policy_denied_without_dispatch=True,reply_permission_denied_without_delivery=True,application_requests_received=3,
                request_calls=3,held_dispatches=1,after_change_reply_ms=4999,fault_dropped_packets=1)
            def output(value):return ('G6_DUAL_RESULT='+json.dumps(value)+'\n1 passed; 0 failed; 0 ignored;').encode()
            self.assertEqual(qa.network_result(output(proof),0,case),proof)
            for key,value in (('real_pool_sources',1),('real_pool_sources',True),('request_calls',4),
                              ('application_requests_received',4),('after_change_reply_ms',5000),
                              ('fault_dropped_packets',0),('policy_denied_without_dispatch',False),('reply_permission_denied_without_delivery',False),
                              ('same_endpoint_and_connection',False)):
                with self.subTest(case=case,key=key),self.assertRaises(qa.IsolationFailure):
                    qa.network_result(output(dict(proof,**{key:value})),0,case)

    def test_pool_cases_require_controller_before_mutation(self):
        with tempfile.TemporaryDirectory() as parent:
            root=Path(parent)/'never-created'
            for case in CASES:
                command=[sys.executable,'-BS',qa.__file__,'--namespace-child','--change','native-dual',
                    '--case',case,'--network-test-bin','never-executed','--gate','never-executed','--root',str(root)]
                result=subprocess.run(command,capture_output=True,text=True,timeout=3)
                self.assertNotEqual(result.returncode,0)
                self.assertFalse(root.exists())
                self.assertEqual(result.stdout,'')
                self.assertNotIn('never-executed',result.stderr)

if __name__=='__main__':unittest.main()
