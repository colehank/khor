from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from khor_lab import mobile


class TerminalPasteProbeTests(unittest.TestCase):
    payload = '\x1b[200~khor 剪贴板测试\x1b[201~'

    def test_delayed_permission_snapshot_can_retry_without_another_paste_tap(self):
        clock = 0
        chunks = []
        commands = []

        def command(path, data):
            nonlocal clock
            commands.append((path, data))
            if len(commands) == 1:
                clock += 75
                raise ValueError('Timed out while fetching snapshot from testmanagerd')
            chunks.append(self.payload)

        with patch.object(mobile, 'time') as timer:
            timer.monotonic.side_effect = lambda: clock
            mobile.wait_for_terminal_paste(command, lambda: chunks, self.payload)
        accept = ('/execute/sync', {'script': 'mobile: alert',
                                    'args': [{'action': 'accept', 'buttonLabel': 'Allow Paste'}]})
        self.assertEqual(commands, [accept, accept])

    def test_previously_allowed_paste_needs_no_alert(self):
        command = Mock()
        mobile.wait_for_terminal_paste(command, lambda: [self.payload], self.payload)
        command.assert_not_called()

    def test_blocked_observation_still_allows_the_original_paste_consent(self):
        accepted = False
        reads = []

        def read_input():
            reads.append(accepted)
            if not accepted:
                raise mobile.WebViewObservationTimeout('WKWebView did not answer an observation')
            return [self.payload]

        def command(path, data):
            nonlocal accepted
            self.assertEqual(path, '/execute/sync')
            self.assertEqual(data, {'script': 'mobile: alert',
                                    'args': [{'action': 'accept', 'buttonLabel': 'Allow Paste'}]})
            accepted = True

        with patch.object(mobile, 'time') as timer:
            timer.monotonic.return_value = 0
            mobile.wait_for_terminal_paste(command, read_input, self.payload)
        self.assertEqual(reads, [False, True])

    def test_observation_loss_still_expires_at_the_paste_deadline(self):
        clock = 0

        def read_input():
            nonlocal clock
            clock += 15
            raise mobile.WebViewObservationTimeout('WKWebView did not answer an observation')

        with patch.object(mobile, 'time') as timer:
            timer.monotonic.side_effect = lambda: clock
            with self.assertRaisesRegex(ValueError, 'single tap delivered no iOS clipboard input'):
                mobile.wait_for_terminal_paste(Mock(side_effect=ValueError('No Allow Paste alert')),
                                              read_input, self.payload)
        self.assertEqual(clock, 180)

    def test_javascript_errors_are_not_treated_as_delayed_observations(self):
        command = Mock()
        with self.assertRaisesRegex(ValueError, 'ReferenceError'):
            mobile.wait_for_terminal_paste(command, Mock(side_effect=ValueError('ReferenceError: broken page')),
                                          self.payload)
        command.assert_not_called()

    def test_empty_or_duplicate_input_fails(self):
        for chunks in ([], [self.payload, self.payload]):
            with self.subTest(chunks=chunks), patch.object(mobile, 'time') as timer:
                timer.monotonic.side_effect = [0, 181]
                with self.assertRaises(ValueError):
                    mobile.wait_for_terminal_paste(Mock(), lambda: chunks, self.payload)
