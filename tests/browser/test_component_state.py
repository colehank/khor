"""Viewport evidence must stay synthetic, finite, nonzero and same-owner."""
import copy
import unittest
from retry_view import confirm_viewport

class ViewportControls(unittest.TestCase):
    def test_fixed_original_viewport_is_accepted(self):
        confirm_viewport(dict(stage='retained_position',same_view=True,mounted=True,before_y=300,after_y=300))

    def test_reset_wrong_view_or_missing_position_is_refused(self):
        good=dict(stage='retained_position',same_view=True,mounted=True,before_y=300,after_y=300)
        for changes in (dict(after_y=0),dict(after_y=301),dict(same_view=False),dict(mounted=False),
                        dict(before_y=0,after_y=0),dict(before_y=True,after_y=True),dict(before_y=10001,after_y=10001),
                        dict(before_y=300.0),dict(stage='loaded'),dict(private='not permitted')):
            row=copy.deepcopy(good);row.update(changes)
            with self.assertRaises(AssertionError):confirm_viewport(row)
        for field in good:
            row=copy.deepcopy(good);del row[field]
            with self.assertRaises(AssertionError):confirm_viewport(row)

if __name__=='__main__':unittest.main()
