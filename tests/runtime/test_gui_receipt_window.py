import unittest
from pathlib import Path
from gui_receipt_window import model, calibrate, MAX_INITIAL_RECEIPTS

class WindowTest(unittest.TestCase):
    def test_source_calibrated(self):
        calibrate((Path(__file__).resolve().parents[2]/'apps/desktop/src/session_view.rs').read_text())
    def test_frozen_gain_gate(self):
        for delivered in (171,200,250,300,350,370):
            observed,calls=model(delivered)
            self.assertLessEqual(observed,370)
            self.assertGreaterEqual(670-observed,300)
            self.assertLessEqual(len(calls),MAX_INITIAL_RECEIPTS)
    def test_no_postponed_baseline(self):
        self.assertEqual(model(1000)[0],670)
        self.assertEqual(model(1000,False)[1],[0,20,70,170,670])
    def test_uncertain_stops_extra(self):
        self.assertEqual(model(1000,unconfirmed_at=270)[1],[0,20,70,170,270,670])

if __name__=='__main__': unittest.main()
