import threading
import unittest
from types import SimpleNamespace
from g5_blackhole_observe import close_interval, observe


class ObservationTests(unittest.TestCase):
    def trace(self,delay=0):
        return SimpleNamespace(changed=threading.Condition(),lifecycle_incomplete=False,
            lifecycle_observations=[dict(stage='action_started',operation='read',elapsed_us=100,observed_at=delay),
                dict(stage='carrier_close_started',operation='read',elapsed_us=5000100,observed_at=5+delay)])

    def run_observation(self,release,delay=0,fault=True):
        now=[5.0]
        def pause(seconds):now[0]+=seconds
        return observe(SimpleNamespace(started=0),self.trace(delay),
            lambda:[0,0,0] if now[0]>=release else [0,0,1],lambda:True,lambda:fault,
            clock=lambda:now[0],pause=pause)

    def test_natural_late_release_preserves_eight_second_red(self):
        value=self.run_observation(30)
        self.assertIs(value['resource_gate_passed'],False)
        self.assertGreaterEqual(value['natural_slot_release_since_admission_ms'],30000)
        self.assertEqual(value['final_counts'],[0,0,0])

    def test_early_release_proves_only_resource_gate(self):
        value=self.run_observation(6)
        self.assertIs(value['resource_gate_passed'],True)
        self.assertNotIn('passed',value)
        self.assertEqual(value['business_budget_ms'],5000)

    def test_clock_uncertainty_is_not_green(self):
        value=self.run_observation(13.5,delay=1)
        self.assertIsNone(value['resource_gate_passed'])
        self.assertTrue(value['resource_gate_incomplete'])

    def test_no_natural_release_is_finite_and_red(self):
        value=self.run_observation(99)
        self.assertIs(value['resource_gate_passed'],False)
        self.assertIsNone(value['natural_slot_release_since_admission_ms'])
        self.assertAlmostEqual(value['observed_until_since_admission_ms'],40000)

    def test_changed_fault_is_not_natural_release(self):
        value=self.run_observation(5,fault=False)
        self.assertEqual(value['errors'],['original_blackhole_changed'])
        self.assertIsNone(value['natural_slot_release_since_admission_ms'])

    def test_missing_or_saturated_trace_is_incomplete(self):
        trace=self.trace();trace.lifecycle_incomplete=True
        self.assertIsNone(close_interval(trace,0))
        trace.lifecycle_incomplete=False;trace.lifecycle_observations=[]
        self.assertIsNone(close_interval(trace,0))

    def test_failed_slot_probe_does_not_become_zero(self):
        def failed():raise PermissionError()
        value=observe(SimpleNamespace(started=0),self.trace(),failed,lambda:True,lambda:True,clock=lambda:5)
        self.assertEqual(value['errors'],['PermissionError'])
        self.assertIsNone(value['final_counts'])


class BoundedListenerTests(unittest.TestCase):
    def test_extended_observer_does_not_extend_original_verdict(self):
        import time
        from g5_business_support import PendingReply
        def receive(left):
            self.assertTrue(39<left<=40)
            return dict(ok=True)
        pending=PendingReply(receive,time.monotonic(),within=40)
        pending.done.wait(.5)
        with self.assertRaises(TimeoutError):pending.before(pending.started-1)
        self.assertEqual(pending.finish()['kind'],'reply')

    def test_owned_stderr_error_invalidates_clock_proof(self):
        trace=ObservationTests().trace();trace.error=RuntimeError('bounded')
        self.assertIsNone(close_interval(trace,0))
