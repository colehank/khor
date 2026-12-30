"""Publication-order controls; no process, GUI or system capture starts."""
import io
import json
import unittest
from unittest.mock import Mock, patch
from workspace_image import capture_ready, capture_diagnostic, complete_png, wait_capture, PNG_HEADER, PNG_END


def state(**changes):
    value=dict(workspace=dict(verified=True,epoch=2,rows=['directory','file'],editor_active=False),
               task_count=1,image_ready=True,glyph_pixels=100)
    value.update(changes)
    return value


class ImageControls(unittest.TestCase):
    def test_editor_closed_or_part_header_alone_is_not_publication(self):
        self.assertTrue(capture_ready(state(),True,2))
        self.assertFalse(capture_ready(state(image_ready=False),True,2))
        self.assertFalse(capture_ready(state(),False,2))
        self.assertFalse(capture_ready(state(glyph_pixels=0),True,2))
        self.assertFalse(capture_ready(state(task_count=True),True,2))
        self.assertFalse(capture_ready(state(workspace=dict(verified=False,epoch=2)),True,2))
        self.assertFalse(capture_ready(state(),True,3))
        path=Mock()
        path.open.return_value=io.BytesIO(PNG_HEADER+b'X'*25)
        self.assertFalse(complete_png(path))

    def test_delayed_publication_waits_within_same_original_deadline(self):
        now=[0.0]
        report,child,image=Mock(),Mock(),Mock()
        child.poll.return_value=None
        report.read_bytes.side_effect=[json.dumps(state(image_ready=False)).encode(),json.dumps(state()).encode()]
        def pause(seconds):now[0]+=seconds
        with patch('workspace_image.complete_png',side_effect=[False,True]):
            result=wait_capture(report,child,image,.1,2,clock=lambda:now[0],pause=pause)
        self.assertTrue(result['image_ready'])
        self.assertEqual(now[0],.05)
        self.assertEqual(report.read_bytes.call_count,2)

    def test_missing_image_cannot_extend_deadline_and_cleanup_does_not_count_as_success(self):
        now=[0.0]
        report,child,image=Mock(),Mock(),Mock()
        child.poll.return_value=None
        report.read_bytes.return_value=json.dumps(state(image_ready=False)).encode()
        def pause(seconds):now[0]+=seconds
        with patch('workspace_image.complete_png',return_value=False), \
             patch('workspace_image.capture_diagnostic',return_value=dict(image_ready=False)):
            with self.assertRaises(TimeoutError) as caught:
                wait_capture(report,child,image,.1,2,clock=lambda:now[0],pause=pause)
        self.assertIn('workspace_image_publication_deadline',str(caught.exception))
        self.assertEqual(now[0],.1)
        child.terminate.assert_not_called()
        child.wait.assert_not_called()

    def test_epoch_change_and_process_exit_fail_without_retargeting_or_recapture(self):
        report,child,image=Mock(),Mock(),Mock()
        child.poll.return_value=None
        changed=state();changed['workspace']['epoch']=3
        report.read_bytes.return_value=json.dumps(changed).encode()
        with patch('workspace_image.capture_diagnostic',return_value={}):
            with self.assertRaisesRegex(AssertionError,'workspace_epoch_changed'):
                wait_capture(report,child,image,10,2,clock=lambda:0)
            child.poll.return_value=1
            with self.assertRaisesRegex(AssertionError,'desktop_exited_before_image'):
                wait_capture(report,child,image,10,2,clock=lambda:0)


if __name__=='__main__':
    unittest.main()
