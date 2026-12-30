"""Pure frame controls, no native app or input."""
import copy
import unittest
from views61_scroll import RecordFrames, preserved


def frame(y=-128, extent=9000, serial=9, **extra):
    return {'command_serial': serial, 'width': 400, 'active_session': {
        'profile': 'cli-records', 'visible': True, 'stream_confirmed': True,
        'fixture_profile0': True, 'view_focused': True, 'scroll_y': y,
        'scroll_max_y': extent, 'reading': False, 'reloading': False,
        'cursor': 105, 'output_bytes': 11000, **extra}}


class Frames(unittest.TestCase):
    def test_transient_negative_before_layout_does_not_establish_scroll(self):
        sample = RecordFrames(9, target=-128)
        self.assertIsNone(sample.consider(frame(extent=0), 1))
        self.assertIsNone(sample.consider(frame(extent=50), 2))
        self.assertIsNone(sample.consider(frame(y=-10000), 3))
        self.assertEqual(sample.accepted, [])
    def test_same_file_revision_is_not_two_fresh_frames(self):
        sample = RecordFrames(9, target=-128)
        first = frame()
        self.assertIsNone(sample.consider(first, 1))
        self.assertIsNone(sample.consider(copy.deepcopy(first), 1))
        second = frame(extent=9100)
        accepted = sample.consider(second, 2)
        self.assertIs(accepted[0], first)
        self.assertIs(accepted[1], second)
    def test_incomplete_or_stale_or_invisible_frames_do_not_qualify(self):
        for value in (frame(serial=8), frame(reading=True), frame(reloading=True),
                      frame(visible=False), frame(y=float('nan')), frame(y=-127)):
            sample = RecordFrames(9, target=-128)
            self.assertIsNone(sample.consider(value, 1))
            self.assertEqual(sample.accepted, [])
    def test_completed_offset_change_resets_initial_stability(self):
        sample = RecordFrames(9, target=-128)
        sample.consider(frame(), 1)
        sample.consider(frame(y=0), 2)
        self.assertEqual(sample.accepted, [])
        self.assertIsNone(sample.consider(frame(), 3))
        self.assertEqual(len(sample.consider(frame(), 4)), 2)
    def test_content_can_grow_without_faking_a_stable_extent(self):
        before = [frame(), frame(extent=9100)]
        returned = [frame(serial=12, extent=9200), frame(serial=12, extent=9300)]
        self.assertTrue(preserved(before, returned)['passed'])
    def test_first_completed_return_at_zero_is_failure_not_retried(self):
        sample = RecordFrames(12)
        first, second = frame(y=0, serial=12), frame(y=0, serial=12, extent=9400)
        sample.consider(first, 1)
        result = sample.consider(second, 2)
        self.assertIs(result[0], first)
        with self.assertRaisesRegex(RuntimeError, 'records_scroll_changed_on_return'):
            preserved([frame(), frame()], result)
    def test_temporary_loss_then_restore_is_not_hidden(self):
        with self.assertRaises(RuntimeError):
            preserved([frame(), frame()], [frame(y=0, serial=12), frame(serial=12)])


if __name__ == '__main__': unittest.main()
