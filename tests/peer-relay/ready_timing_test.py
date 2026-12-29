import unittest
from ready_timing import confirm_original_deadline, segments


class ReadyTimingTests(unittest.TestCase):
    def test_old_fault_relative_success_cannot_hide_original_deadline(self):
        # Fault took .8s after dispatch; old 4.8s fault-relative check was green.
        self.assertLess((5.6-.8)*1000,5000)
        with self.assertRaises(AssertionError):confirm_original_deadline(0,5.6)
        self.assertEqual(confirm_original_deadline(0,4.999),4999)
        with self.assertRaises(AssertionError):confirm_original_deadline(0,5)
        with self.assertRaises(AssertionError):confirm_original_deadline(2,1)
    def test_fixture_write_is_separate_and_missing_never_zero(self):
        value=segments(dict(original_read_sent=0,node_read_buffered=.1,
                            fault_write_started=.11,fault_write_finished=.91,
                            fault_installed=.92,business_received=1.5))
        self.assertAlmostEqual(value['fixture_fault_write'],800)
        self.assertAlmostEqual(value['original_read_to_business'],1500)
        self.assertIsNone(segments({})['fixture_fault_write'])
        self.assertIsNone(segments(dict(fault_write_started=2,fault_write_finished=1))['fixture_fault_write'])


if __name__=='__main__':unittest.main()
