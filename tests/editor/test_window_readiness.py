"""Deterministic diagnostics; no GUI, credentials or subprocess required."""
import unittest
from window import readiness, assert_report, assert_running


class ReadinessTests(unittest.TestCase):
    def test_actual_missing_workbench_image_assertion(self):
        report = {"result": "编辑窗口已关闭", "image_ready": False,
                  "task_count": 1, "active_task": "private-id", "glyph_pixels": 0}
        diagnostic = readiness("private-path", report, True)
        with self.assertRaises(AssertionError) as error:
            assert_report(report, diagnostic)
        self.assertIn("workbench_image_missing", str(error.exception))
        self.assertNotIn("private", str(error.exception))

    def test_actual_early_exit_assertion(self):
        with self.assertRaises(AssertionError) as error:
            assert_running(1, readiness("khor-editor-qa:opened\nprivate-path", None, False))
        self.assertIn("workbench_exited", str(error.exception))
        self.assertIn("opened", str(error.exception))
        self.assertNotIn("private", str(error.exception))

    def test_positive_close(self):
        self.assertEqual(readiness('', {'result': '编辑窗口已关闭', 'image_ready': True}, True)['phase'], 'workbench_closed')

    def test_each_interrupted_phase(self):
        for phase in ('opening', 'opened', 'editor_initial_sent', 'save_confirmed', 'serve_returned', 'child_exited'):
            with self.subTest(phase=phase):
                self.assertEqual(readiness('khor-editor-qa:' + phase, None, False)['phase'], phase)

    def test_confirmation_without_image(self):
        self.assertEqual(readiness('khor-editor-qa:diff_confirmed', None, False)['phase'], 'no_image_after_diff_confirmation')

    def test_draft_kept_is_not_success(self):
        self.assertEqual(readiness('khor-editor-qa:unconfirmed_access_draft_kept\nkhor-editor-qa:serve_returned', None, False)['phase'], 'unconfirmed_access_draft_kept')

    def test_untrusted_output_excluded(self):
        self.assertEqual(readiness('secret\nkhor-editor-qa:private-path', None, False), {'phase': 'no_editor_phase_observed', 'observed': [], 'editor_image': False})


if __name__ == '__main__':
    unittest.main()
