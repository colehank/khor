import unittest
from read_choice_contract import *


class FrozenContract(unittest.TestCase):
    def test_repeated_material_gain_not_jitter_or_one_lucky_reply(self):
        self.assertTrue(repeated_gain([300]*3,[80,90,85],2100))
        for p,c,span in (([300]*3,[80],2100),([100]*3,[95]*3,2100),
                         ([300]*3,[80,160,80],2100),([300]*3,[80]*3,1900),
                         ([300]*3,[80]*3,8001),([300]*3,[80,320,80],2100)):
            self.assertFalse(repeated_gain(p,c,span))
    def test_late_old_request_cross_context_missing_and_expired_fail_closed(self):
        sample=dict(request_started_us=20,completed_us=30,observed_at_us=40,context=('same-view','same-generation','same-grant'))
        self.assertTrue(fresh_pair(sample,15,sample['context']))
        self.assertFalse(fresh_pair(sample,25,sample['context']))
        self.assertFalse(fresh_pair(sample,15,('other-view',)))
        self.assertFalse(fresh_pair({},15,sample['context']))
        self.assertFalse(fresh_pair(dict(sample,observed_at_us=2_000_031),15,sample['context']))
    def test_fixed_work_caps(self):
        self.assertEqual(CANDIDATES,1)
        self.assertEqual(EXTRA_SENTINEL_READS+EXTRA_MEASURED_READS,4)
        self.assertEqual(PREPARE_MS,750)
        self.assertEqual(READ_MS,500)
        self.assertGreaterEqual(COOLDOWN_MS,EPISODE_MS)


if __name__=='__main__':unittest.main()
