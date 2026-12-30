"""Viewport evidence must stay synthetic, finite, nonzero and same-owner."""
import copy
import unittest
from retry_view import confirm_partial_setup, confirm_partial_viewport, confirm_viewport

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

class PartialDocumentControls(unittest.TestCase):
    def test_same_first_get_prefix_still_loading_has_a_retained_position(self):
        confirm_partial_setup(True,False,1)
        confirm_partial_viewport(dict(stage='retained_partial_position',same_view=True,mounted=True,
                                      before_y=300,after_y=300,loading_before_stop=True))

    def test_complete_unheld_replayed_or_replaced_document_is_not_partial_proof(self):
        for setup in ((False,False,1),(True,True,1),(True,False,2),(True,False,True)):
            with self.assertRaises(AssertionError):confirm_partial_setup(*setup)
        good=dict(stage='retained_partial_position',same_view=True,mounted=True,before_y=300,after_y=300,loading_before_stop=True)
        for changes in (dict(loading_before_stop=False),dict(loading_before_stop=1),dict(same_view=False),
                        dict(after_y=0),dict(stage='retained_position'),dict(unreviewed='private')):
            with self.assertRaises(AssertionError):confirm_partial_viewport(dict(good,**changes))
        for key in good:
            row=dict(good);del row[key]
            with self.assertRaises(AssertionError):confirm_partial_viewport(row)


if __name__=='__main__':unittest.main()
