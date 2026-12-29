import json
import unittest
from read_choice_observe import observations


def line(key,row):return json.dumps({key:row}).encode()+b'\n'


class ChoiceObservation(unittest.TestCase):
    def test_actual_rejection_and_costs_are_retained_without_reinterpreting_verdict(self):
        gate=dict(stage='gate',reason='unstable',pairs=3,marker_us=1,observed_us=9,span_us=2100000)
        pair=dict(primary_us=4,candidate_us=2,primary_issued_us=1,primary_completed_us=5,candidate_issued_us=5,candidate_completed_us=7)
        rows=observations(line('read_choice_sample',pair)+line('read_choice_observation',gate))
        self.assertEqual(rows['paired_costs'],[pair]);self.assertEqual(rows['decisions'],[gate]);self.assertFalse(rows['incomplete'])
        self.assertNotIn('passed',rows)

    def test_missing_saturated_unknown_or_sensitive_fields_never_pass(self):
        self.assertTrue(observations(b'')['incomplete'])
        self.assertTrue(observations(line('read_choice_observation',dict(incomplete=True)))['incomplete'])
        trigger=dict(stage='trigger',reason='trigger_window_lost',primary_us=2296650,slow_reads=1,previous_completion_gap_us=2296650)
        self.assertFalse(observations(line('read_choice_observation',trigger))['incomplete'])
        for invalid in (dict(trigger,private='secret'),dict(trigger,reason='arbitrary'),dict(trigger,slow_reads=True)):
            with self.assertRaises(ValueError):observations(line('read_choice_observation',invalid))


if __name__=='__main__':unittest.main()
