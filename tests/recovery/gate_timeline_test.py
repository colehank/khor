"""Bounded local controls. No service binaries, public network, or input execution."""
import json
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import MagicMock, patch
from gate_timeline import Timeline, Release, category, reply_category, leaf_failure, LEAF_FAILURES
from runtime_gate import RuntimeGate
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'peer-relay'))
from local_trace import LocalTrace


class TimelineTests(unittest.TestCase):
    def timeline(self):
        now = [100.0]
        return now, Timeline(100.0, clock=lambda: now[0])

    def test_first_failure_is_frozen_before_cleanup_refusal(self):
        now, timeline = self.timeline()
        timeline.emit('barrier_armed', 'original_read')
        now[0] += 1.8
        timeline.emit('barrier_expired', 'original_read')
        timeline.fail('barrier_timeout')
        frozen = timeline.snapshot()['first_failure']
        now[0] += .02
        timeline.begin_cleanup()
        timeline.emit('end_started', 'original_session')
        timeline.emit('server_refusal', 'target', 'node_refused')
        timeline.fail('other')
        result = timeline.snapshot()
        self.assertEqual(result['first_failure'], frozen)
        self.assertFalse(frozen['cleanup'])
        self.assertTrue(result['events'][-1]['cleanup'])
        self.assertGreater(result['events'][-1]['elapsed_us'], frozen['elapsed_us'])
        result['first_failure']['events'].clear()
        self.assertTrue(timeline.snapshot()['first_failure']['events'])
        self.assertEqual(leaf_failure(timeline.snapshot()), 'fixture_barrier_timeout')

    def test_release_records_scenario_and_cleanup_without_changing_event(self):
        _, timeline = self.timeline()
        release = Release(timeline, 'original_read')
        self.assertFalse(release.is_set())
        release.set()
        self.assertTrue(release.wait(0))
        timeline.begin_cleanup()
        release.set()
        Release(timeline, 'carrier_probe').set()
        rows = [row for row in timeline.snapshot()['events'] if row['event'] == 'release_requested']
        self.assertEqual([row['category'] for row in rows], ['scenario', 'already_set', 'cleanup'])
        self.assertTrue(rows[1]['cleanup'])

    def test_bounds_vocabulary_and_no_private_text(self):
        _, timeline = self.timeline()
        for _ in range(Timeline.LIMIT + 3): timeline.emit('node_started', 'carrier_probe')
        timeline.fail('barrier_timeout')
        data = timeline.snapshot()
        self.assertEqual(len(data['events']), Timeline.LIMIT)
        self.assertGreater(data['dropped'], 0)
        for args in [('private-id',), ('node_started', '/private/path'), ('node_started', 'input', 'cookie')]:
            with self.assertRaises(AssertionError): timeline.emit(*args)
        self.assertEqual(reply_category({'ok': False, 'value': 'secret arbitrary body'}), 'node_refused')
        self.assertEqual(reply_category({'ok': False, 'value': 'session not found'}), 'node_session_missing')
        self.assertEqual(reply_category({'ok': 'true'}), 'invalid_reply')
        self.assertEqual(category(RuntimeError('secret arbitrary body')), 'other')
        self.assertNotIn('secret', json.dumps(data))
        self.assertEqual(leaf_failure({'first_failure': {'category': {'private': 1}}}), 'missing_evidence')
        self.assertIn(leaf_failure({}), LEAF_FAILURES)

    def test_gate_classifies_selected_barrier_without_exporting_ids(self):
        gate = RuntimeGate.__new__(RuntimeGate)
        gate.session = {'id': 'private-selected'}
        gate.barriers = {}
        self.assertEqual(gate.operation('Read', 'private-selected', 0), 'selected_read')
        gate.barriers[('private-selected', 'Read', None, 0)] = None
        self.assertEqual(gate.operation('Read', 'private-selected', 0), 'original_read')
        self.assertEqual(gate.operation('Read', 'private-selected', 2**64-1), 'carrier_probe')
        self.assertEqual(gate.operation('Read', 'private-sibling', 0), 'sibling_read')

    def test_server_pipe_uses_same_clock_and_cleanup_origin(self):
        now, timeline = self.timeline()
        timeline.fail('barrier_timeout')
        timeline.begin_cleanup()
        now[0] += 2
        read, write = os.pipe()
        stream = os.fdopen(read, 'rb', buffering=0)
        trace = LocalTrace(stream, timeline=timeline, origin='target')
        try:
            os.write(write, b'{"peer_refusal":{"check":"node_refused"}}\n')
            trace.wait(b'node_refused', 1)
            rows = timeline.snapshot()['events']
            row = next(row for row in rows if row['event'] == 'server_refusal')
            self.assertEqual(row['elapsed_us'], 2_000_000)
            self.assertTrue(row['cleanup'])
            self.assertEqual(row['category'], 'node_refused')
        finally:
            os.close(write); trace.finish(); stream.close()

    def test_unknown_server_vocabulary_cannot_leak_or_disappear(self):
        _, timeline = self.timeline()
        read, write = os.pipe()
        stream = os.fdopen(read, 'rb', buffering=0)
        trace = LocalTrace(stream, timeline=timeline, origin='target')
        os.write(write, b'{"peer_refusal":{"check":"secret-private-id"}}\n')
        os.close(write)
        try:
            with self.assertRaises(ValueError): trace.finish()
            result = timeline.snapshot()
            self.assertEqual(result['first_failure']['category'], 'scope_error')
            self.assertNotIn('secret-private-id', json.dumps(result))
        finally:
            stream.close()

    def mock_gate(self, timeline):
        gate = RuntimeGate.__new__(RuntimeGate)
        gate.timeline = timeline
        gate.session = {'id': 'private-selected'}
        gate.sessions = {'private-selected': 'private-generation'}
        gate.endpoint = {'version': 1, 'cookie': 'private-test-cookie'}
        gate.original = {'port': 1, 'cookie': 'private-backend-cookie'}
        gate.calls, gate.events, gate.receipts, gate.errors = [], [], [], []
        gate.barriers = {}
        gate.pause, gate.pause_cursor, gate.on_read = None, None, None
        gate.slots = MagicMock()
        return gate

    def test_actual_gate_negative_reply_is_separate_from_transport_and_cleanup(self):
        for cleanup in (False, True):
            with self.subTest(cleanup=cleanup):
                _, timeline = self.timeline()
                if cleanup:
                    timeline.fail('barrier_timeout'); timeline.begin_cleanup()
                gate = self.mock_gate(timeline)
                frame = {'version': 1, 'cookie': 'private-test-cookie', 'op': {
                    'Read': {'session': 'private-selected', 'generation': 'private-generation', 'cursor': 2**64-1}}}
                with patch.object(gate, 'read', side_effect=[frame, {'ok': False, 'value': 'secret-body'}]), \
                     patch.object(gate, 'write'), patch('runtime_gate.socket.create_connection', return_value=MagicMock()):
                    gate.call(MagicMock())
                result = timeline.snapshot()
                returned = next(row for row in result['events'] if row['event'] == 'node_returned')
                self.assertEqual(returned['category'], 'node_refused')
                self.assertEqual(returned['operation'], 'carrier_probe')
                self.assertEqual(returned['cleanup'], cleanup)
                self.assertEqual(gate.errors, [])
                self.assertNotIn('secret-body', json.dumps(result))
                self.assertNotIn('private-', json.dumps(result))

    def test_actual_gate_expiry_freezes_before_main_cleanup(self):
        now, timeline = self.timeline()
        gate = self.mock_gate(timeline)
        import threading
        entered, release = threading.Event(), MagicMock()
        def expired(*_):
            now[0] += 1.8
            return False
        release.wait.side_effect = expired
        entered.hits, entered.reply = 0, None
        gate.barriers[('private-selected', 'Read', None, 0)] = (entered, release)
        frame = {'version': 1, 'cookie': 'private-test-cookie', 'op': {
            'Read': {'session': 'private-selected', 'generation': 'private-generation', 'cursor': 0}}}
        with patch.object(gate, 'read', side_effect=[frame, {'ok': True, 'value': {'bytes': [65]}}]), \
             patch.object(gate, 'write'), patch('runtime_gate.socket.create_connection', return_value=MagicMock()):
            gate.call(MagicMock())
        self.assertEqual(gate.errors, ['BarrierTimeout'])
        self.assertEqual(timeline.snapshot()['first_failure']['category'], 'barrier_timeout')
        self.assertFalse(timeline.snapshot()['first_failure']['cleanup'])
        self.assertEqual(entered.hits, 1)
        self.assertNotIn('client_returned', [row['event'] for row in timeline.snapshot()['events']])


if __name__ == '__main__':
    unittest.main()
