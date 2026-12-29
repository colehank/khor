"""Lightweight negative controls for real-fixture evidence accounting."""
import json
import unittest
from read_choice import check_counts, shutdown_diagnostics, check_new_binding, within_resource_gate


class DispatchEvidence(unittest.TestCase):
    def test_baseline_and_real_extra_caps(self):
        check_counts(6,6,0,[],choice=False)
        events=['episode_started','candidate_prepared_read_only',*(['candidate_read_measured']*3),'selected_read_only']
        check_counts(6,10,1,events,choice=True)
        for count,sentinel,rows in ((9,1,events),(11,1,events),(10,0,events),(10,2,events),(10,1,events[:-1]),(10,1,events+['episode_started'])):
            with self.assertRaises(AssertionError):check_counts(6,count,sentinel,rows,choice=True)

    def test_missing_and_extra_evidence_never_passes_as_zero(self):
        for count in (None,False,-1,6.0):
            with self.assertRaises(AssertionError):check_counts(6,count,0,[],choice=False)
        for count,events in ((7,[]),(6,['episode_started'])):
            with self.assertRaises(AssertionError):check_counts(6,count,0,events,choice=False)


class ShutdownEvidence(unittest.TestCase):
    def test_fixed_stages_and_monotonic_values_only(self):
        def data(*rows):return b'\n'.join(json.dumps({'read_choice_shutdown':v}).encode() for v in rows)
        valid=[dict(stage='signal_received',elapsed_us=1),dict(stage='foreground_dropped_endpoint_close_started',elapsed_us=2),dict(stage='endpoint_close_finished',elapsed_us=1000002)]
        self.assertEqual(shutdown_diagnostics(data(*valid)),valid)
        self.assertEqual(shutdown_diagnostics(data(*valid[:2])),valid[:2])
        for invalid in (dict(stage='private',elapsed_us=3),dict(stage='endpoint_close_finished',elapsed_us=True),dict(stage='endpoint_close_finished',elapsed_us=0),dict(stage='endpoint_close_finished',elapsed_us=3,private='secret')):
            with self.assertRaises(ValueError):shutdown_diagnostics(data(*valid[:2],invalid))
        with self.assertRaises(ValueError):shutdown_diagnostics(data(*valid,valid[-1]))
        with self.assertRaises(ValueError):shutdown_diagnostics(b'{"read_choice_shutdown":bad')


class GenerationPremise(unittest.TestCase):
    def test_end_or_reused_generation_is_not_a_new_binding(self):
        old=dict(id='old-session',generation='old-generation')
        check_new_binding(old,dict(id='current-session',generation='current-generation'))
        for invalid in (old,dict(id='current-session',generation='old-generation'),dict(id='old-session',generation='current-generation'),dict(id='current-session')):
            with self.assertRaises(AssertionError):check_new_binding(old,invalid)


class ResourceDeadline(unittest.TestCase):
    def test_late_zero_or_unknown_counts_cannot_pass(self):
        self.assertTrue(within_resource_gate(7.999,[0,0,0]))
        for elapsed,counts in ((8,[0,0,0]),(8.01,[0,0,0]),(1,[0,0,1]),(1,None),(1,[False,0,0])):
            self.assertFalse(within_resource_gate(elapsed,counts))


if __name__=='__main__':unittest.main()
